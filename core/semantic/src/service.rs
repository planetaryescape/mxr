use crate::pace::{IndexingPace, PowerReader};
use crate::{BackfillStart, SemanticEngine, SemanticHit, SemanticIndexJob};
use anyhow::{anyhow, Result};
use mxr_config::SemanticConfig;
use mxr_core::id::MessageId;
use mxr_core::types::{
    SemanticChunkSourceKind, SemanticProfile, SemanticProfileRecord, SemanticRuntimeMetrics,
    SemanticStatusSnapshot,
};
use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::{mpsc, oneshot, Semaphore};
use tokio::task::JoinHandle;

#[cfg(feature = "local")]
type TestEmbedder =
    std::sync::Arc<dyn Fn(SemanticProfile, &[String]) -> Result<Vec<Vec<f32>>> + Send + Sync>;

#[derive(Clone)]
pub struct SemanticServiceHandle {
    tx: mpsc::Sender<SemanticCommand>,
    runtime_metrics: Arc<Mutex<SemanticRuntimeMetrics>>,
}

enum SemanticCommand {
    ApplyConfig {
        config: SemanticConfig,
        resp: oneshot::Sender<Result<()>>,
    },
    StatusSnapshot {
        resp: oneshot::Sender<Result<SemanticStatusSnapshot>>,
    },
    NeedsBackendMigration {
        resp: oneshot::Sender<Result<bool>>,
    },
    UseProfile {
        profile: SemanticProfile,
        resp: oneshot::Sender<Result<SemanticProfileRecord>>,
    },
    InstallProfile {
        profile: SemanticProfile,
        resp: oneshot::Sender<Result<SemanticProfileRecord>>,
    },
    ReindexActive {
        force: bool,
        resp: oneshot::Sender<Result<SemanticProfileRecord>>,
    },
    BackfillActive {
        resp: oneshot::Sender<Result<SemanticProfileRecord>>,
    },
    BackfillActiveLimited {
        limit: u32,
        resp: oneshot::Sender<Result<SemanticProfileRecord>>,
    },
    IngestMessages {
        message_ids: Vec<MessageId>,
        resp: oneshot::Sender<Result<()>>,
    },
    EnqueueIngest {
        message_ids: Vec<MessageId>,
        resp: oneshot::Sender<Result<()>>,
    },
    ForgetMessages {
        message_ids: Vec<MessageId>,
        resp: oneshot::Sender<()>,
    },
    Search {
        query: String,
        limit: usize,
        allowed_source_kinds: Vec<SemanticChunkSourceKind>,
        resp: oneshot::Sender<Result<Vec<SemanticHit>>>,
    },
    Shutdown {
        resp: oneshot::Sender<()>,
    },
    #[cfg(feature = "local")]
    SetTestEmbedder {
        embedder: TestEmbedder,
        resp: oneshot::Sender<Result<()>>,
    },
}

struct PendingIngest {
    message_id: MessageId,
    enqueued_at: Instant,
}

/// The index pass the worker is stepping through, plus everyone waiting on
/// it. Only one runs at a time: they all rewrite the same profile row, so a
/// second pass would corrupt the first one's status and progress.
struct ActivePass {
    request: PassRequest,
    job: SemanticIndexJob,
    waiters: Vec<oneshot::Sender<Result<SemanticProfileRecord>>>,
}

/// What was asked for, so a duplicate request can join instead of being
/// refused.
#[derive(Clone, Copy, Eq, PartialEq)]
enum PassRequest {
    Reindex {
        force: bool,
    },
    UseProfile(SemanticProfile),
    /// The limit is part of the identity: a caller asking for 200 messages
    /// must not be handed the result of a 10,000-message pass it did not ask
    /// for, so only an identical request joins.
    Backfill {
        limit: u32,
    },
}

impl PassRequest {
    fn describe(self) -> &'static str {
        match self {
            Self::Reindex { .. } => "reindex",
            Self::UseProfile(_) => "profile activation",
            Self::Backfill { .. } => "backfill",
        }
    }

    fn asked_for_by_a_person(self) -> bool {
        matches!(
            self,
            Self::Reindex { .. }
                | Self::Backfill {
                    limit: DEFAULT_BACKFILL_LIMIT
                }
        )
    }
}

fn pass_busy_error(active: PassRequest, requested: PassRequest) -> anyhow::Error {
    anyhow!(
        "semantic {} already running; retry the {} when it finishes",
        active.describe(),
        requested.describe()
    )
}

/// Messages pulled off the ingest queue per iteration. Batching them lets the
/// engine fill embedding calls with chunks from many messages while keeping
/// each iteration short enough to stay responsive to commands.
const INGEST_BATCH_MESSAGES: usize = 64;

pub(crate) const MAX_DEFERRED_COMMANDS: usize = 256;

const DEFAULT_BACKFILL_LIMIT: u32 = 10_000;

/// Fans one pass outcome out to every caller waiting on it.
///
/// `anyhow::Error` does not clone, so only one waiter can be handed the
/// original. That goes to the first - the caller whose request started the
/// pass; anyone who joined it later gets the rendered message.
fn respond_all(
    waiters: Vec<oneshot::Sender<Result<SemanticProfileRecord>>>,
    result: Result<SemanticProfileRecord>,
) {
    let mut waiters = waiters.into_iter();
    let Some(starter) = waiters.next() else {
        return;
    };
    for waiter in waiters {
        let _ = waiter.send(match &result {
            Ok(record) => Ok(record.clone()),
            Err(error) => Err(anyhow!("{error:#}")),
        });
    }
    let _ = starter.send(result);
}

impl SemanticServiceHandle {
    /// `background_db` gates this worker's DB-touching work below the
    /// reader-pool size so background ingest can never starve
    /// interactive/status queries of connections. A permit is held across
    /// each unit of work (embedding compute + writes) the worker runs: one
    /// ingest batch, or one page of a reindex.
    pub fn start(
        engine: SemanticEngine,
        background_db: Arc<Semaphore>,
        read_power: PowerReader,
    ) -> (Self, JoinHandle<()>) {
        Self::start_paced(engine, background_db, IndexingPace::new(read_power))
    }

    pub(crate) fn start_paced(
        engine: SemanticEngine,
        background_db: Arc<Semaphore>,
        mut pace: IndexingPace,
    ) -> (Self, JoinHandle<()>) {
        let (tx, mut rx) = mpsc::channel::<SemanticCommand>(32);
        let runtime_metrics = Arc::new(Mutex::new(SemanticRuntimeMetrics::default()));
        let worker_metrics = runtime_metrics.clone();
        let handle = tokio::spawn(async move {
            let mut engine = engine;
            if let Err(error) = engine.reclaim_interrupted_index_passes().await {
                tracing::warn!("could not reclaim interrupted semantic passes: {error}");
            }
            let mut pending = VecDeque::<PendingIngest>::new();
            let mut pending_ids = HashSet::<MessageId>::new();
            let mut pass: Option<ActivePass> = None;
            let mut deferred = VecDeque::<SemanticCommand>::new();

            loop {
                while let Some(command) = deferred.pop_front().or_else(|| rx.try_recv().ok()) {
                    if handle_command(
                        &mut engine,
                        &mut pending,
                        &mut pending_ids,
                        &mut pass,
                        &worker_metrics,
                        deferred_messages(&deferred),
                        command,
                    )
                    .await
                    .is_err()
                    {
                        abandon_pass(&mut engine, pass.take()).await;
                        return;
                    }
                }

                if let Some(took) = engine.take_finished_build_time() {
                    pace.worked(took);
                }
                let waiting = match pass.as_ref() {
                    Some(active) => !active.request.asked_for_by_a_person(),
                    None => !pending.is_empty() || engine.index_build_due(),
                };
                let hold_until = if waiting { pace.hold().await } else { None };
                if let Ok(mut metrics) = worker_metrics.lock() {
                    metrics.power_saving = pace.saving().filter(|_| waiting);
                }
                if let Some(hold_until) = hold_until {
                    engine.evict_idle_resources();
                    let wake_at = engine
                        .next_idle_eviction()
                        .map_or(hold_until, |eviction| hold_until.min(eviction.into()));
                    tokio::select! {
                        biased;
                        command = rx.recv() => match command {
                            Some(command) => deferred.push_back(command),
                            None => break,
                        },
                        () = engine.index_build_ready() => {}
                        () = tokio::time::sleep_until(wake_at) => {}
                    }
                    continue;
                }

                let step = if let Some(active) = pass.as_mut() {
                    let work = async {
                        let _bg_permit = background_db.acquire().await;
                        let started = Instant::now();
                        let step = engine.index_job_step(&mut active.job).await;
                        pace.worked(started.elapsed());
                        step
                    };
                    let step =
                        run_while_accepting(work, &mut rx, &mut deferred, &worker_metrics).await;
                    publish_runtime_metrics(&engine, &worker_metrics);
                    Some(step)
                } else {
                    None
                };
                if let Some(step) = step {
                    match step {
                        Ok(true) => {}
                        Ok(false) => {
                            if let Some(active) = pass.take() {
                                let result = engine.finish_index_job(active.job).await;
                                respond_all(active.waiters, result);
                            }
                        }
                        Err(error) => {
                            tracing::error!("semantic index pass failed: {error}");
                            if let Some(active) = pass.take() {
                                engine.fail_index_job(active.job, &error).await;
                                respond_all(active.waiters, Err(error));
                            }
                        }
                    }
                    continue;
                }

                if !pending.is_empty() {
                    let batch = pending
                        .drain(..INGEST_BATCH_MESSAGES.min(pending.len()))
                        .collect::<Vec<_>>();
                    let queue_wait = batch
                        .iter()
                        .map(|item| item.enqueued_at.elapsed())
                        .max()
                        .unwrap_or_default();
                    let message_ids = batch
                        .into_iter()
                        .map(|item| {
                            pending_ids.remove(&item.message_id);
                            item.message_id
                        })
                        .collect::<Vec<_>>();
                    if let Ok(mut metrics) = worker_metrics.lock() {
                        metrics.queue_depth = pending.len() as u32;
                        metrics.in_flight = message_ids.len() as u32;
                        metrics.last_queue_wait_ms = Some(queue_wait.as_millis() as u64);
                    }
                    let started_at = Instant::now();
                    let work = async {
                        let _bg_permit = background_db.acquire().await;
                        let started = Instant::now();
                        let result = engine.ingest_messages(&message_ids).await;
                        pace.worked(started.elapsed());
                        result
                    };
                    let result =
                        run_while_accepting(work, &mut rx, &mut deferred, &worker_metrics).await;
                    publish_runtime_metrics(&engine, &worker_metrics);
                    if let Ok(mut metrics) = worker_metrics.lock() {
                        metrics.queue_depth = (pending.len() + deferred_messages(&deferred)) as u32;
                        metrics.in_flight = 0;
                    }
                    match result {
                        Ok(()) => {
                            tracing::trace!(
                                messages = message_ids.len(),
                                queue_wait_ms = queue_wait.as_secs_f64() * 1000.0,
                                elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
                                "semantic background ingest processed"
                            );
                        }
                        Err(error) => {
                            tracing::error!(
                                messages = message_ids.len(),
                                queue_wait_ms = queue_wait.as_secs_f64() * 1000.0,
                                elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
                                "semantic background ingest failed: {error}"
                            );
                        }
                    }
                    continue;
                }

                engine.evict_idle_resources();
                if let Err(error) = engine.poll_index_builds().await {
                    tracing::warn!("semantic index rebuild failed to start: {error}");
                }

                let wake_at = match (engine.next_index_build_retry(), engine.next_idle_eviction()) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                let command = tokio::select! {
                    biased;
                    command = rx.recv() => command,
                    () = engine.index_build_ready() => continue,
                    () = sleep_until_opt(wake_at) => continue,
                };
                let Some(command) = command else {
                    break;
                };
                if handle_command(
                    &mut engine,
                    &mut pending,
                    &mut pending_ids,
                    &mut pass,
                    &worker_metrics,
                    0,
                    command,
                )
                .await
                .is_err()
                {
                    break;
                }
            }
            abandon_pass(&mut engine, pass.take()).await;
        });
        (
            Self {
                tx,
                runtime_metrics,
            },
            handle,
        )
    }

    pub async fn apply_config(&self, config: SemanticConfig) -> Result<()> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::ApplyConfig {
                config,
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    /// Read the last observed runtime metrics without queuing behind indexing
    /// or loading profile records from the database.
    pub fn runtime_metrics(&self) -> Result<SemanticRuntimeMetrics> {
        if self.tx.is_closed() {
            return Err(worker_stopped());
        }
        self.runtime_metrics
            .lock()
            .map(|metrics| metrics.clone())
            .map_err(|_| anyhow!("semantic runtime metrics lock poisoned"))
    }

    pub async fn status_snapshot(&self) -> Result<SemanticStatusSnapshot> {
        let runtime_metrics = self.runtime_metrics()?;
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::StatusSnapshot { resp: resp_tx })
            .await
            .map_err(closed_error)?;
        let mut snapshot = resp_rx.await.map_err(|_| worker_stopped())??;
        snapshot.runtime.queue_depth = runtime_metrics.queue_depth;
        snapshot.runtime.in_flight = runtime_metrics.in_flight;
        snapshot.runtime.power_saving = runtime_metrics.power_saving;
        if runtime_metrics.last_queue_wait_ms.is_some() {
            snapshot.runtime.last_queue_wait_ms = runtime_metrics.last_queue_wait_ms;
        }
        Ok(snapshot)
    }

    pub async fn use_profile(&self, profile: SemanticProfile) -> Result<SemanticProfileRecord> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::UseProfile {
                profile,
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn install_profile(&self, profile: SemanticProfile) -> Result<SemanticProfileRecord> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::InstallProfile {
                profile,
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn reindex_active(&self) -> Result<SemanticProfileRecord> {
        self.reindex(false).await
    }

    /// Reindex that re-embeds every message even when its stored vectors look
    /// current: the recovery path for a corrupt or mixed-model index.
    pub async fn reindex(&self, force: bool) -> Result<SemanticProfileRecord> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::ReindexActive {
                force,
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn backfill_active(&self) -> Result<SemanticProfileRecord> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::BackfillActive { resp: resp_tx })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn backfill_active_limited(&self, limit: u32) -> Result<SemanticProfileRecord> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::BackfillActiveLimited {
                limit,
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn ingest_messages(&self, message_ids: &[MessageId]) -> Result<()> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::IngestMessages {
                message_ids: message_ids.to_vec(),
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn enqueue_ingest_messages(&self, message_ids: &[MessageId]) -> Result<()> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::EnqueueIngest {
                message_ids: message_ids.to_vec(),
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    /// Forgets messages deleted from the store: no in-memory snippet or hit
    /// for them survives this call, and the index is queued for the rebuild
    /// that drops their vectors.
    pub async fn forget_messages(&self, message_ids: &[MessageId]) -> Result<()> {
        if message_ids.is_empty() {
            return Ok(());
        }
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::ForgetMessages {
                message_ids: message_ids.to_vec(),
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())
    }

    pub async fn search(
        &self,
        query: &str,
        limit: usize,
        allowed_source_kinds: &[SemanticChunkSourceKind],
    ) -> Result<Vec<SemanticHit>> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::Search {
                query: query.to_string(),
                limit,
                allowed_source_kinds: allowed_source_kinds.to_vec(),
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn needs_backend_migration(&self) -> Result<bool> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::NeedsBackendMigration { resp: resp_tx })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }

    pub async fn request_shutdown(&self) -> Result<()> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::Shutdown { resp: resp_tx })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?;
        Ok(())
    }

    #[cfg(feature = "local")]
    #[doc(hidden)]
    pub async fn set_test_embedder<F>(&self, embedder: F) -> Result<()>
    where
        F: Fn(SemanticProfile, &[String]) -> Result<Vec<Vec<f32>>> + Send + Sync + 'static,
    {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(SemanticCommand::SetTestEmbedder {
                embedder: std::sync::Arc::new(embedder),
                resp: resp_tx,
            })
            .await
            .map_err(closed_error)?;
        resp_rx.await.map_err(|_| worker_stopped())?
    }
}

async fn run_while_accepting<F: Future>(
    work: F,
    rx: &mut mpsc::Receiver<SemanticCommand>,
    deferred: &mut VecDeque<SemanticCommand>,
    runtime_metrics: &Mutex<SemanticRuntimeMetrics>,
) -> F::Output {
    tokio::pin!(work);
    loop {
        let accepting = deferred.len() < MAX_DEFERRED_COMMANDS
            && !matches!(deferred.back(), Some(SemanticCommand::Shutdown { .. }));
        tokio::select! {
            biased;
            output = &mut work => return output,
            Some(command) = rx.recv(), if accepting => {
                if let SemanticCommand::EnqueueIngest { message_ids, .. } = &command {
                    if let Ok(mut metrics) = runtime_metrics.lock() {
                        metrics.queue_depth += message_ids.len() as u32;
                    }
                }
                deferred.push_back(acknowledge_infallible(command));
            }
        }
    }
}

fn deferred_messages(deferred: &VecDeque<SemanticCommand>) -> usize {
    deferred
        .iter()
        .map(|command| match command {
            SemanticCommand::EnqueueIngest { message_ids, .. } => message_ids.len(),
            _ => 0,
        })
        .sum()
}

fn acknowledge_infallible(command: SemanticCommand) -> SemanticCommand {
    match command {
        SemanticCommand::ApplyConfig { config, resp } => {
            let _ = resp.send(Ok(()));
            SemanticCommand::ApplyConfig {
                config,
                resp: oneshot::channel().0,
            }
        }
        SemanticCommand::EnqueueIngest { message_ids, resp } => {
            let _ = resp.send(Ok(()));
            SemanticCommand::EnqueueIngest {
                message_ids,
                resp: oneshot::channel().0,
            }
        }
        other => other,
    }
}

async fn handle_command(
    engine: &mut SemanticEngine,
    pending: &mut VecDeque<PendingIngest>,
    pending_ids: &mut HashSet<MessageId>,
    pass: &mut Option<ActivePass>,
    runtime_metrics: &Arc<Mutex<SemanticRuntimeMetrics>>,
    still_deferred: usize,
    command: SemanticCommand,
) -> Result<()> {
    match command {
        SemanticCommand::ApplyConfig { config, resp } => {
            engine.apply_config(config);
            let _ = resp.send(Ok(()));
        }
        SemanticCommand::StatusSnapshot { resp } => {
            let _ = resp.send(engine.status_snapshot().await);
        }
        SemanticCommand::NeedsBackendMigration { resp } => {
            let result = if pass.is_some() {
                Ok(false)
            } else {
                engine.needs_backend_migration().await
            };
            let _ = resp.send(result);
        }
        SemanticCommand::InstallProfile { profile, resp } => {
            let _ = resp.send(engine.install_profile(profile).await);
        }
        SemanticCommand::ReindexActive { force, resp } => {
            let request = PassRequest::Reindex { force };
            if let Some(resp) = claim_pass(pass, request, resp) {
                let begun = engine.begin_reindex(force).await;
                install_pass(pass, request, resp, begun);
            }
        }
        SemanticCommand::UseProfile { profile, resp } => {
            let request = PassRequest::UseProfile(profile);
            if let Some(resp) = claim_pass(pass, request, resp) {
                let begun = engine.begin_use_profile(profile).await;
                install_pass(pass, request, resp, begun);
            }
        }
        SemanticCommand::BackfillActive { resp } => {
            begin_backfill(engine, pass, DEFAULT_BACKFILL_LIMIT, resp).await;
        }
        SemanticCommand::BackfillActiveLimited { limit, resp } => {
            begin_backfill(engine, pass, limit, resp).await;
        }
        SemanticCommand::IngestMessages { message_ids, resp } => {
            let result = if let Some(active) = pass.as_ref() {
                Err(anyhow!(
                    "semantic {} in progress; enqueue the ingest or retry when it finishes",
                    active.request.describe()
                ))
            } else {
                engine.ingest_messages(&message_ids).await
            };
            let _ = resp.send(result);
        }
        SemanticCommand::EnqueueIngest { message_ids, resp } => {
            if !message_ids.is_empty() {
                engine.reset_backfill_cursors();
            }
            let enqueued_at = Instant::now();
            for message_id in message_ids {
                if pending_ids.insert(message_id.clone()) {
                    pending.push_back(PendingIngest {
                        message_id,
                        enqueued_at,
                    });
                }
            }
            if let Ok(mut metrics) = runtime_metrics.lock() {
                metrics.queue_depth = (pending.len() + still_deferred) as u32;
            }
            tracing::trace!(queued = pending.len(), "semantic ingest enqueued");
            let _ = resp.send(Ok(()));
        }
        SemanticCommand::ForgetMessages { message_ids, resp } => {
            let forgotten = message_ids.iter().collect::<HashSet<_>>();
            pending.retain(|item| !forgotten.contains(&item.message_id));
            pending_ids.retain(|message_id| !forgotten.contains(message_id));
            if let Ok(mut metrics) = runtime_metrics.lock() {
                metrics.queue_depth = (pending.len() + still_deferred) as u32;
            }
            engine.forget_messages(&message_ids);
            let _ = resp.send(());
        }
        SemanticCommand::Search {
            query,
            limit,
            allowed_source_kinds,
            resp,
        } => {
            let _ = resp.send(engine.search(&query, limit, &allowed_source_kinds).await);
        }
        SemanticCommand::Shutdown { resp } => {
            let _ = resp.send(());
            return Err(anyhow!("semantic shutdown requested"));
        }
        #[cfg(feature = "local")]
        SemanticCommand::SetTestEmbedder { embedder, resp } => {
            engine.set_test_embedder(embedder);
            let _ = resp.send(Ok(()));
        }
    }
    publish_runtime_metrics(engine, runtime_metrics);
    Ok(())
}

fn publish_runtime_metrics(engine: &SemanticEngine, shared: &Arc<Mutex<SemanticRuntimeMetrics>>) {
    if let Ok(mut metrics) = shared.lock() {
        metrics.last_extract_ms = engine.runtime_metrics.last_extract_ms;
        metrics.last_embedding_prep_ms = engine.runtime_metrics.last_embedding_prep_ms;
        metrics.last_ingest_ms = engine.runtime_metrics.last_ingest_ms;
    }
}

/// Starts a backfill pass, or answers straight away when the profile has
/// nothing missing: an empty pass would rewrite the profile row as `indexing`
/// and queue an ANN rebuild for no gain.
async fn begin_backfill(
    engine: &mut SemanticEngine,
    pass: &mut Option<ActivePass>,
    limit: u32,
    resp: oneshot::Sender<Result<SemanticProfileRecord>>,
) {
    let request = PassRequest::Backfill { limit };
    let Some(resp) = claim_pass(pass, request, resp) else {
        return;
    };
    let begun = match engine.begin_backfill(limit).await {
        Ok(BackfillStart::Started(job)) => Ok(job),
        Ok(BackfillStart::NothingToDo(record)) => {
            let _ = resp.send(Ok(record));
            return;
        }
        Err(error) => Err(error),
    };
    install_pass(pass, request, resp, begun);
}

/// Decides what to do with a pass request while another may be running.
///
/// An identical request joins the live pass; a different one is refused,
/// because index passes all rewrite the same profile row and overlapping them
/// corrupts its status and progress. Returns the responder only when the
/// caller should begin a new pass.
fn claim_pass(
    pass: &mut Option<ActivePass>,
    request: PassRequest,
    resp: oneshot::Sender<Result<SemanticProfileRecord>>,
) -> Option<oneshot::Sender<Result<SemanticProfileRecord>>> {
    match pass.as_mut() {
        Some(active) if active.request == request => {
            active.waiters.push(resp);
            None
        }
        Some(active) => {
            let _ = resp.send(Err(pass_busy_error(active.request, request)));
            None
        }
        None => Some(resp),
    }
}

fn install_pass(
    pass: &mut Option<ActivePass>,
    request: PassRequest,
    resp: oneshot::Sender<Result<SemanticProfileRecord>>,
    begun: Result<SemanticIndexJob>,
) {
    match begun {
        Ok(job) => {
            *pass = Some(ActivePass {
                request,
                job,
                waiters: vec![resp],
            });
        }
        Err(error) => {
            let _ = resp.send(Err(error));
        }
    }
}

/// Waits until `deadline`, or forever when there is nothing to wait for.
async fn sleep_until_opt(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
        None => std::future::pending::<()>().await,
    }
}

/// Marks a pass the worker will never finish as failed, so its profile row
/// does not sit on `Indexing` until the next daemon start notices it.
async fn abandon_pass(engine: &mut SemanticEngine, pass: Option<ActivePass>) {
    let Some(active) = pass else {
        return;
    };
    let error = anyhow!("semantic worker stopped before the index pass finished");
    engine.fail_index_job(active.job, &error).await;
    respond_all(active.waiters, Err(error));
}

fn closed_error<T>(_error: mpsc::error::SendError<T>) -> anyhow::Error {
    anyhow!("semantic service unavailable")
}

fn worker_stopped() -> anyhow::Error {
    anyhow!("semantic service worker stopped")
}

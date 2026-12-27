#![cfg_attr(
    test,
    expect(
        clippy::panic,
        reason = "tests panic with diagnostic context for direct failures"
    )
)]

use crate::loops;
use crate::reindex::{reindex_for, ReindexProgress};
use crate::serve::{
    drain_connection_tasks, serve_client_connection, BULK_CONCURRENCY_LIMIT,
    CONNECTION_DRAIN_TIMEOUT, REQUEST_CONCURRENCY_LIMIT,
};
use crate::state::AppState;
use anyhow::Context;
pub(crate) use mxr_protocol::classify_health;
pub(crate) use mxr_sdk::daemon_process::resolve_daemon_socket;
use mxr_sdk::daemon_process::{
    clear_daemon_pid_file_if_owned, inspect_socket_state, write_daemon_pid_file_with_fake_only,
    SocketState,
};
use mxr_transport::{
    BoxedIo, PeerInfo, ServerTransport, TransportError, TransportListener, UdsServerTransport,
};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// CLI-time overrides for the HTTP bridge. Always merged on top of the
/// `[bridge]` section in `~/.config/mxr/config.toml`.
#[derive(Debug, Clone, Default)]
pub struct BridgeOverrides {
    pub disabled: bool,
    pub port: Option<u16>,
}

pub async fn run_daemon() -> anyhow::Result<()> {
    run_daemon_with_overrides(BridgeOverrides::default()).await
}

/// `mxr daemon --stdio` — serve exactly ONE connection over this process's
/// stdin/stdout, the LSP/inetd model (phase 5b, transport adapters).
///
/// The process IS the daemon for the lifetime of one stdio connection: it
/// acquires the same exclusive state as a socket daemon (so it cannot run
/// alongside one), serves the single connection through the generic serve core
/// over `tokio::io::join(stdin, stdout)`, and exits when stdin closes
/// (connection lifetime = process lifetime). No UDS socket is bound and no HTTP
/// bridge is started — a stdio server owns exactly one client.
///
/// Peer trust: [`PeerInfo::local`] (`LocalProcess`) — the spawner is the
/// authenticator (discovery §7), exactly like the in-process transport. No
/// token handshake.
///
/// **Stdout discipline:** frames own stdout. Tracing is file-only in this mode
/// (the dispatcher calls `init_tracing(false)`, as for `dial-stdio`); nothing on
/// this path writes to stdout before or during serving. Diagnostics and the
/// index-lock conflict message go to stderr.
///
/// It runs the socket daemon's startup maintenance too, which rebuilds a stale
/// or missing lexical index from SQLite and ends the startup rebuild hold.
pub async fn run_stdio() -> anyhow::Result<()> {
    let state = Arc::new(match AppState::new().await {
        Ok(state) => state,
        Err(error) if is_index_lock_error(&error.to_string()) => {
            anyhow::bail!(
                "Cannot start a --stdio daemon: another daemon already holds the runtime lock. \
                 Stop it first, or connect to it with `mxr daemon dial-stdio`.\nOriginal error: {error}"
            );
        }
        Err(error) => return Err(error),
    });
    #[cfg(feature = "langfuse")]
    let llm_tracing = crate::llm_tracing::start();

    let history_prune = loops::spawn_history_prune_loop(state.clone());
    state.register_background_task("history_prune_loop", history_prune);
    let startup_handle = spawn_startup_maintenance(state.clone());
    state.register_startup_maintenance(startup_handle);

    let request_semaphore = Arc::new(Semaphore::new(REQUEST_CONCURRENCY_LIMIT));
    let bulk_semaphore = Arc::new(Semaphore::new(BULK_CONCURRENCY_LIMIT));
    let event_rx = state.event_tx.subscribe();
    let shutdown_rx = state.shutdown_receiver();

    let stream = tokio::io::join(tokio::io::stdin(), tokio::io::stdout());
    serve_client_connection(
        stream,
        state.clone(),
        request_semaphore,
        bulk_semaphore,
        PeerInfo::local(),
        None,
        event_rx,
        shutdown_rx,
    )
    .await;

    state.request_shutdown();
    state.shutdown_runtime_tasks(Duration::from_secs(5)).await;
    #[cfg(feature = "langfuse")]
    if let Some(llm_tracing) = llm_tracing {
        llm_tracing.shutdown().await;
    }
    Ok(())
}

pub async fn run_daemon_with_overrides(bridge_overrides: BridgeOverrides) -> anyhow::Result<()> {
    let client_autostart = std::env::var_os("MXR_DAEMON_CLIENT_AUTOSTART").is_some();
    if client_autostart {
        anyhow::ensure!(
            !mxr_config::hosting_daemon_desired_stopped()?,
            "Hosted daemon was explicitly stopped; client startup was cancelled"
        );
    }
    let sock_path = resolve_daemon_socket()?;
    if let Some(parent) = sock_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if matches!(
        inspect_socket_state(&sock_path).await,
        SocketState::Reachable
    ) {
        anyhow::bail!(
            "Daemon already running at {}. Use `mxr status` or `mxr logs --level error`, or stop the existing daemon before rerunning `mxr daemon --foreground`.",
            sock_path.display()
        );
    }

    let state = Arc::new(match AppState::new().await {
        Ok(state) => state,
        Err(error) if is_index_lock_error(&error.to_string()) => {
            anyhow::bail!(
                "Daemon already running (search index is locked by another process) at {}. Use `mxr status` or `mxr logs --level error`, or stop the existing daemon.\nOriginal error: {error}",
                sock_path.display()
            );
        }
        Err(error) => return Err(error),
    });
    let startup_gate = if client_autostart {
        let gate = tokio::task::spawn_blocking(mxr_config::lock_hosting_daemon_startup).await??;
        anyhow::ensure!(
            !mxr_config::hosting_daemon_desired_stopped()?,
            "Hosted daemon was stopped during initialization; no provider work was started"
        );
        Some(gate)
    } else {
        None
    };
    #[cfg(feature = "langfuse")]
    let llm_tracing = crate::llm_tracing::start();

    let tcp_cfg = mxr_config::load_config()
        .map(|config| config.transports.tcp)
        .unwrap_or_default();
    let auth_token: Option<Arc<str>> = if tcp_cfg.enabled {
        match mxr_config::resolve_daemon_token(true) {
            Ok(Some(token)) => Some(Arc::from(token.as_str())),
            Ok(None) => None,
            Err(error) => {
                anyhow::bail!("could not resolve the daemon token for the TCP transport: {error}");
            }
        }
    } else {
        None
    };
    let transports = build_transports(&sock_path, &tcp_cfg);
    let mut listeners: Vec<Box<dyn TransportListener>> = Vec::with_capacity(transports.len());
    for transport in &transports {
        match transport.bind().await {
            Ok(listener) => {
                tracing::info!("Daemon listening on {}", listener.endpoint());
                listeners.push(listener);
            }
            Err(error) => {
                for listener in &mut listeners {
                    let _ = listener.cleanup().await;
                }
                return Err(error.into());
            }
        }
    }

    let mut shutdown_signals = match ShutdownSignals::install() {
        Ok(signals) => signals,
        Err(error) => {
            for listener in &mut listeners {
                let _ = listener.cleanup().await;
            }
            state.shutdown_runtime_tasks(Duration::from_secs(5)).await;
            return Err(error);
        }
    };

    let mut connections = JoinSet::new();
    let serve_result: anyhow::Result<()> = async {
        let fake_only_accounts = state.is_fake_only_profile().await;
        write_daemon_pid_file_with_fake_only(fake_only_accounts)?;
        let request_semaphore = Arc::new(Semaphore::new(REQUEST_CONCURRENCY_LIMIT));
        let bulk_semaphore = Arc::new(Semaphore::new(BULK_CONCURRENCY_LIMIT));

        loops::reconcile_interrupted_syncs(&state).await;

        if let Err(error) = state.store.mark_interrupted_assistant_turns().await {
            tracing::warn!(%error, "could not mark interrupted assistant turns");
        }

        crate::handler::job_recovery::mark_interrupted_mutation_jobs(&state).await;

        let forgets_shutdown = state.shutdown_receiver();
        let forgets_handle = tokio::spawn(crate::message_deletion::drain_pending_forgets_periodically(
            state.clone(),
            forgets_shutdown,
        ));
        state.register_background_task("pending_forgets_loop", forgets_handle);

        loops::spawn_sync_loops(state.clone());
        state.register_background_task(
            "attachment_downloads_loop",
            tokio::spawn(crate::attachment_downloads::run_loop(
                state.clone(),
                state.shutdown_receiver(),
            )),
        );
        #[cfg(target_os = "macos")]
        state.register_background_task(
            "raycast_loop",
            tokio::spawn(loops::raycast_loop(state.clone(), state.shutdown_receiver())),
        );
        let startup_handle = spawn_startup_maintenance(state.clone());
        state.register_startup_maintenance(startup_handle);

        let llm_bg_handle = crate::llm_background::spawn(state.clone());
        state.register_background_task("llm_background_loop", llm_bg_handle);

        let snooze_state = state.clone();
        let snooze_shutdown = state.shutdown_receiver();
        let snooze_handle = tokio::spawn(loops::snooze_loop(snooze_state, snooze_shutdown));
        state.register_snooze_loop(snooze_handle);

        let reminders_state = state.clone();
        let reminders_shutdown = state.shutdown_receiver();
        let reminders_handle = tokio::spawn(loops::auto_reminders_loop(
            reminders_state,
            reminders_shutdown,
        ));
        state.register_auto_reminders_loop(reminders_handle);

        let todo_state = state.clone();
        let todo_shutdown = state.shutdown_receiver();
        let todo_handle = tokio::spawn(loops::todo_loop(todo_state, todo_shutdown));
        state.register_todo_loop(todo_handle);

        let microsoft_state = state.clone();
        let microsoft_shutdown = state.shutdown_receiver();
        let microsoft_handle = tokio::spawn(loops::microsoft_todo_loop(
            microsoft_state,
            microsoft_shutdown,
        ));
        state.register_microsoft_todo_loop(microsoft_handle);

        let records_state = state.clone();
        let records_shutdown = state.shutdown_receiver();
        let records_handle = tokio::spawn(loops::records_loop(records_state, records_shutdown));
        state.register_records_loop(records_handle);

        let sends_state = state.clone();
        let sends_shutdown = state.shutdown_receiver();
        let sends_handle = tokio::spawn(loops::scheduled_sends_loop(sends_state, sends_shutdown));
        state.register_scheduled_sends_loop(sends_handle);

        let draft_sync_state = state.clone();
        let draft_sync_shutdown = state.shutdown_receiver();
        let draft_sync_handle =
            tokio::spawn(loops::draft_sync_loop(draft_sync_state, draft_sync_shutdown));
        state.register_draft_sync_loop(draft_sync_handle);

        let push_handle = tokio::spawn(crate::handler::provider_push::run_loop(
            state.clone(),
            state.shutdown_receiver(),
        ));
        state.register_background_task("provider_push_loop", push_handle);

        let search_handle = tokio::spawn(crate::handler::search_loop(
            state.clone(),
            state.shutdown_receiver(),
        ));
        state.register_background_task("search_reindex_loop", search_handle);

        let reconciler_state = state.clone();
        let reconciler_shutdown = state.shutdown_receiver();
        let reconciler_handle = tokio::spawn(loops::reply_pair_reconciler_loop(
            reconciler_state,
            reconciler_shutdown,
        ));
        state.register_reply_pair_reconciler(reconciler_handle);

        let contacts_state = state.clone();
        let contacts_shutdown = state.shutdown_receiver();
        let contacts_handle = tokio::spawn(loops::contacts_refresher_loop(
            contacts_state,
            contacts_shutdown,
        ));
        state.register_contacts_refresher(contacts_handle);

        let announcer_handle = tokio::spawn(loops::contacts_refreshed_announcer(
            state.clone(),
            state.contacts_refresh.subscribe_refreshed(),
        ));
        state.register_background_task("contacts_refreshed_announcer", announcer_handle);

        let mail_changed_handle = tokio::spawn(loops::mail_changed_announcer(state.clone()));
        state.register_background_task("mail_changed_announcer", mail_changed_handle);

        let wrapped_warmer_state = state.clone();
        let wrapped_warmer_shutdown = state.shutdown_receiver();
        let wrapped_warmer_handle = tokio::spawn(loops::wrapped_warmer_loop(
            wrapped_warmer_state,
            wrapped_warmer_shutdown,
        ));
        state.register_wrapped_warmer(wrapped_warmer_handle);

        let assessment_state = state.clone();
        let assessment_shutdown = state.shutdown_receiver();
        let assessment_handle = tokio::spawn(crate::handler::assessments::reconciler_loop(
            assessment_state,
            mxr_semantic::IndexingPace::new(Arc::new(crate::power::read)),
            assessment_shutdown,
        ));
        state.register_background_task("assessments_reconciler", assessment_handle);

        let mode_cache_state = state.clone();
        let mode_cache_shutdown = state.shutdown_receiver();
        let mode_cache_handle = tokio::spawn(crate::handler::mode_cache::refresher_loop(
            mode_cache_state,
            mode_cache_shutdown,
        ));
        state.register_background_task("mode_cache_refresher", mode_cache_handle);

        let activity_prune_state = state.clone();
        let activity_prune_shutdown = state.shutdown_receiver();
        let activity_prune_handle = tokio::spawn(loops::activity_prune_loop(
            activity_prune_state,
            activity_prune_shutdown,
        ));
        state.register_background_task("activity_prune_loop", activity_prune_handle);

        let history_prune_handle = loops::spawn_history_prune_loop(state.clone());
        state.register_background_task("history_prune_loop", history_prune_handle);

        let mutation_dedup_state = state.clone();
        let mutation_dedup_shutdown = state.shutdown_receiver();
        let mutation_dedup_handle = tokio::spawn(loops::mutation_dedup_prune_loop(
            mutation_dedup_state,
            mutation_dedup_shutdown,
        ));
        state.register_background_task("mutation_dedup_prune_loop", mutation_dedup_handle);

        if !bridge_overrides.disabled {
            match crate::bridge::spawn_bridge_loop(
                state.clone(),
                &bridge_overrides,
                sock_path.clone(),
            )
            .await
            {
                Ok(Some(handle)) => {
                    state.register_bridge_loop(handle);
                }
                Ok(None) => {
                    tracing::info!("bridge disabled by config");
                }
                Err(crate::bridge::BridgeStartupError::Bind { addr, error }) => {
                    tracing::warn!(
                        %addr,
                        %error,
                        "HTTP bridge disabled because its port is unavailable"
                    );
                }
                Err(error) => {
                    anyhow::bail!("bridge startup failed: {error}");
                }
            }
        } else {
            tracing::info!("bridge disabled by --no-bridge flag");
        }

        drop(startup_gate);
        let mut desired_state_tick=tokio::time::interval(Duration::from_secs(1));
        let mut operator_stop_deadline:Option<tokio::time::Instant>=None;
        let mut shutdown_rx = state.shutdown_receiver();
        let idle_exit_after = crate::idle_exit::idle_exit_after();
        let mut idle_since = tokio::time::Instant::now();

        loop {
            let idle_deadline = idle_exit_after
                .filter(|_| connections.is_empty())
                .map(|after| idle_since + after);
            tokio::select! {
                _=desired_state_tick.tick(),if client_autostart=> {
                    if !matches!(mxr_config::hosting_daemon_desired_stopped(),Ok(false)) {
                        if let Some(deadline)=operator_stop_deadline {
                            if tokio::time::Instant::now()>=deadline {state.request_shutdown();break;}
                        } else {
                            tracing::info!("Hosted daemon draining after durable operator stop");
                            state.begin_remote_drain(5);
                            let status=state.remote_lifecycle.snapshot(chrono::Utc::now().timestamp());
                            let remaining=status.deadline_at.map_or(5000, |at|at.saturating_mul(1000).saturating_sub(chrono::Utc::now().timestamp_millis())).clamp(0,5000) as u64;
                            operator_stop_deadline=Some(tokio::time::Instant::now()+Duration::from_millis(remaining));
                        }
                    } else {operator_stop_deadline=None;}
                }
                joined = connections.join_next(), if !connections.is_empty() => {
                    match joined {
                        Some(Ok(())) => {}
                        Some(Err(error)) => {
                            tracing::warn!("client connection task failed: {error}");
                        }
                        None => {}
                    }
                    if connections.is_empty() {
                        idle_since = tokio::time::Instant::now();
                    }
                }
                () = sleep_until_deadline(idle_deadline) => {
                    match state.store.list_accounts().await {
                        Ok(accounts) if !crate::idle_exit::has_real_account(&accounts) => {
                            tracing::info!(
                                idle_secs = idle_exit_after.unwrap_or_default().as_secs(),
                                "no real account and no client connected; stopping idle daemon"
                            );
                            state.request_shutdown();
                            break;
                        }
                        Ok(_) => {}
                        Err(error) => {
                            tracing::warn!(%error, "could not list accounts for idle exit; staying up");
                        }
                    }
                    idle_since = tokio::time::Instant::now();
                }
                changed = shutdown_rx.changed() => {
                    if changed.is_ok() && *shutdown_rx.borrow_and_update() {
                        tracing::info!("Daemon shutdown requested; stopping IPC accept loop");
                        break;
                    }
                }
                signal = shutdown_signals.recv() => {
                    let signal = signal?;
                    tracing::info!("{signal} received; stopping IPC accept loop");
                    state.request_shutdown();
                    break;
                }
                accepted = accept_any(&mut listeners), if !listeners.is_empty() => {
                    let (stream, peer) = accepted?;
                    let state = state.clone();
                    let request_semaphore = request_semaphore.clone();
                    let bulk_semaphore = bulk_semaphore.clone();
                    let event_rx = state.event_tx.subscribe();
                    let connection_shutdown_rx = state.shutdown_receiver();
                    let auth_token = auth_token.clone();

                    connections.spawn(async move {
                        serve_client_connection(
                            stream,
                            state,
                            request_semaphore,
                            bulk_semaphore,
                            peer,
                            auth_token,
                            event_rx,
                            connection_shutdown_rx,
                        )
                        .await;
                    });
                }
            }
        }
        Ok(())
    }
    .await;

    let _hosting_drain_guard = if matches!(mxr_config::hosting_service_installed(), Ok(true)) {
        mxr_config::begin_hosting_drain("daemon_shutdown", 30).ok()
    } else {
        None
    };

    for listener in &mut listeners {
        listener.stop_accepting().await;
    }
    drain_connection_tasks(&mut connections, CONNECTION_DRAIN_TIMEOUT).await;
    state.shutdown_runtime_tasks(Duration::from_secs(5)).await;
    #[cfg(feature = "langfuse")]
    if let Some(llm_tracing) = llm_tracing {
        llm_tracing.shutdown().await;
    }
    for listener in &mut listeners {
        let _ = listener.cleanup().await;
    }
    drop(listeners);
    clear_daemon_pid_file_if_owned();
    serve_result
}

#[derive(Clone, Copy)]
enum ShutdownSignal {
    Interrupt,
    #[cfg(unix)]
    Terminate,
}

impl std::fmt::Display for ShutdownSignal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            #[cfg(unix)]
            Self::Interrupt => "SIGINT",
            #[cfg(not(unix))]
            Self::Interrupt => "Ctrl-C",
            #[cfg(unix)]
            Self::Terminate => "SIGTERM",
        })
    }
}

#[cfg(unix)]
struct ShutdownSignals {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl ShutdownSignals {
    fn install() -> anyhow::Result<Self> {
        use tokio::signal::unix::{signal, SignalKind};

        let interrupt = signal(SignalKind::interrupt())
            .context("failed to register SIGINT shutdown handler")?;
        let terminate = signal(SignalKind::terminate())
            .context("failed to register SIGTERM shutdown handler")?;
        Ok(Self {
            interrupt,
            terminate,
        })
    }

    async fn recv(&mut self) -> anyhow::Result<ShutdownSignal> {
        tokio::select! {
            received = self.interrupt.recv() => {
                received.context("SIGINT signal stream ended")?;
                Ok(ShutdownSignal::Interrupt)
            }
            received = self.terminate.recv() => {
                received.context("SIGTERM signal stream ended")?;
                Ok(ShutdownSignal::Terminate)
            }
        }
    }
}

#[cfg(not(unix))]
struct ShutdownSignals {
    interrupt: std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<()>> + Send>>,
}

#[cfg(not(unix))]
impl ShutdownSignals {
    fn install() -> anyhow::Result<Self> {
        Ok(Self {
            interrupt: Box::pin(tokio::signal::ctrl_c()),
        })
    }

    async fn recv(&mut self) -> anyhow::Result<ShutdownSignal> {
        self.interrupt
            .as_mut()
            .await
            .context("failed to receive Ctrl-C while daemon was running")?;
        Ok(ShutdownSignal::Interrupt)
    }
}

/// Sleeps until `deadline`, or forever when there is none.
async fn sleep_until_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// Accept from whichever bound transport is ready first. `select_all` over the
/// listeners' accept futures; the loser futures are dropped (accept is
/// cancel-safe per the `TransportListener::accept` contract). After each accept
/// the slice is rotated by one so a continuously-ready earlier listener cannot
/// starve later ones — round-robin fairness. No-op for the single UDS listener
/// configured this phase, but keeps the multi-transport claim honest.
async fn accept_any(
    listeners: &mut [Box<dyn TransportListener>],
) -> Result<(BoxedIo, PeerInfo), TransportError> {
    let result = {
        let futures = listeners.iter_mut().map(|listener| listener.accept());
        let (result, _index, _remaining) = futures::future::select_all(futures).await;
        result
    };
    listeners.rotate_left(1);
    result
}

/// Build the configured server transports. Factory match over config (provider
/// pattern): the Unix domain socket is always on; the TCP-loopback transport is
/// added when `[transports.tcp]` opts in. Its bind address is validated here so
/// an obviously-wrong `bind` fails fast with a clear message; a non-loopback
/// address is refused again at `TcpServerTransport::bind` as defense in depth.
fn build_transports(
    sock_path: &Path,
    tcp_cfg: &mxr_config::TcpTransportConfig,
) -> Vec<Box<dyn ServerTransport>> {
    let mut transports: Vec<Box<dyn ServerTransport>> =
        vec![Box::new(UdsServerTransport::new(sock_path.to_path_buf()))];

    if tcp_cfg.enabled {
        match tcp_cfg.bind.parse::<std::net::IpAddr>() {
            Ok(ip) if mxr_transport::is_loopback_ip(ip) => {
                let addr = std::net::SocketAddr::new(ip, tcp_cfg.port);
                transports.push(Box::new(mxr_transport::TcpServerTransport::new(addr)));
            }
            Ok(ip) => {
                tracing::warn!(
                    bind = %ip,
                    "ignoring [transports.tcp]: non-loopback bind is refused (use 127.0.0.1 or ::1)"
                );
            }
            Err(error) => {
                tracing::warn!(
                    bind = %tcp_cfg.bind,
                    %error,
                    "ignoring [transports.tcp]: bind is not a valid IP address"
                );
            }
        }
    }

    transports
}

pub(crate) fn current_daemon_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub(crate) fn current_build_id() -> String {
    mxr_sdk::current_daemon_build_id()
}

pub(crate) async fn search_requires_repair(state: &AppState, total_messages: u32) -> bool {
    if total_messages == 0 {
        return false;
    }

    match tokio::time::timeout(
        Duration::from_millis(50),
        state
            .search
            .search("*", 1, 0, mxr_core::types::SortOrder::DateDesc),
    )
    .await
    {
        Ok(Ok(results)) => results.results.is_empty(),
        Ok(Err(_)) => true,
        Err(_) => false,
    }
}

fn is_index_lock_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("lockbusy")
        || lower.contains("lockfile")
        || lower.contains("could not acquire lock")
        || lower.contains("failed to acquire index lock")
        || lower.contains("failed to acquire lockfile")
        || lower.contains("already an `indexwriter` working")
        || lower.contains("already an indexwriter working")
}

fn spawn_startup_maintenance(state: Arc<AppState>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Err(error) = run_startup_maintenance(state).await {
            tracing::warn!("startup maintenance failed: {error}");
        }
    })
}

/// Event text for a scheduled send that may not have finished before a restart.
///
/// The outcome query needs the account. The draft row normally still holds it,
/// so the text names it. Without the row, the text says where to find the
/// account instead of printing a placeholder to copy.
fn lost_scheduled_send_message(
    draft_id: &mxr_core::DraftId,
    account_id: Option<&mxr_core::AccountId>,
) -> String {
    let query = match account_id {
        Some(account_id) => {
            format!("Query mxr send-outcome 'draft:{draft_id}' --account {account_id}")
        }
        None => format!(
            "The draft is no longer stored. Find its account with mxr accounts, then query mxr send-outcome 'draft:{draft_id}' with that account"
        ),
    };
    format!(
        "Scheduled send for draft {draft_id} may not have completed (daemon restarted mid-send). {query}; do not resend blindly."
    )
}

async fn run_startup_maintenance(state: Arc<AppState>) -> anyhow::Result<()> {
    match state.store.prune_decisions_without_evidence().await {
        Ok(0) => {}
        Ok(pruned) => tracing::info!(
            pruned,
            "startup: removed decisions whose cited mail is all deleted"
        ),
        Err(error) => tracing::warn!("startup: decision cleanup failed: {error}"),
    }

    if !state.is_restore_pending() {
        if let Ok(lost) = state.store.list_lost_scheduled_sends().await {
            for entry in &lost {
                tracing::warn!(
                    draft_id = %entry.draft_id,
                    "startup: scheduled send may not have completed before a daemon restart; \
                     query the send outcome; do not resend blindly"
                );
                let account_id = match state.store.get_draft(&entry.draft_id).await {
                    Ok(draft) => draft.map(|draft| draft.account_id),
                    Err(error) => {
                        tracing::warn!(%error, "startup: could not read the draft for a lost scheduled send");
                        None
                    }
                };
                let _ = state
                    .store
                    .insert_event(
                        "warn",
                        "scheduled_send",
                        &lost_scheduled_send_message(&entry.draft_id, account_id.as_ref()),
                        None,
                        Some(&format!("draft_id={}", entry.draft_id)),
                    )
                    .await;
                let _ = state
                    .store
                    .record_scheduled_send_outcome(
                        &entry.draft_id,
                        entry.attempted_at,
                        "interrupted",
                    )
                    .await;
            }
            if !lost.is_empty() {
                tracing::warn!(
                count = lost.len(),
                "startup: surfaced scheduled sends that may not have completed before a restart"
            );
            }
        }
    }
    let total_messages = state.store.count_all_messages().await.unwrap_or_default();
    let stale_content = state.lexical_content_stale.get();
    if total_messages == 0 && stale_content.is_none() {
        state.search.end_startup_rebuild(true);
        return Ok(());
    }

    let indexed_messages = state.search.num_docs().await.unwrap_or_default();

    if crate::reindex::startup_rebuild_needed(
        stale_content.is_some(),
        total_messages,
        indexed_messages,
    ) {
        let reason = if stale_content.is_some() {
            tracing::info!("Lexical index predates the current indexed text; rebuilding");
            crate::reindex::REASON_CONTENT_VERSION
        } else {
            crate::reindex::REASON_FULL_REINDEX
        };
        tracing::info!(
            indexed_messages,
            total_messages,
            "Reindexing lexical index from SQLite"
        );
        let rebuilt = reindex_for(
            &state.search,
            &state.store,
            reason,
            |progress| match progress {
                ReindexProgress::Starting { total } => {
                    tracing::info!(total, "Lexical reindex started");
                }
                ReindexProgress::Indexing { indexed, total }
                    if indexed == total || indexed % 10_000 == 0 =>
                {
                    tracing::info!(indexed, total, "Lexical reindex progress");
                }
                ReindexProgress::Indexing { .. } => {}
                ReindexProgress::Complete { indexed } => {
                    tracing::info!(indexed, "Lexical reindex complete");
                }
            },
        )
        .await;
        state.search.end_startup_rebuild(rebuilt.is_ok());
        rebuilt?;
        if let Some(index_path) = stale_content {
            mxr_search::record_lexical_content_version(index_path)?;
        }
    } else {
        state.search.end_startup_rebuild(true);
    }

    crate::handler::drain_search_reindex_pending(&state).await;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{classify_health, run_startup_maintenance, spawn_startup_maintenance};
    use crate::{handler::handle_request, state::AppState};
    use chrono::Utc;
    use mxr_core::{
        id::{MessageId, ThreadId},
        types::{Address, Envelope, MessageFlags, UnsubscribeMethod},
    };
    use mxr_protocol::{DaemonHealthClass, IpcMessage, IpcPayload, Request, Response};
    use std::sync::Arc;

    #[test]
    fn a_degraded_snapshot_never_reads_as_healthy() {
        assert_eq!(
            classify_health(&[], false, false, true),
            DaemonHealthClass::Degraded
        );
        assert_eq!(
            classify_health(&[], false, false, false),
            DaemonHealthClass::Healthy
        );
        assert_eq!(
            classify_health(&[], false, true, true),
            DaemonHealthClass::RestartRequired
        );
    }

    /// A stale entry leaves the document count unchanged, so only the
    /// pending-reindex marks can bring startup to it.
    #[tokio::test]
    async fn startup_maintenance_reindexes_messages_marked_stale() {
        let state = Arc::new(AppState::in_memory().await.expect("state"));
        let stale = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(state.default_account_id())
            .subject("staleword subject")
            .build();
        state
            .search
            .apply_batch(mxr_search::SearchUpdateBatch {
                entries: vec![mxr_search::SearchIndexEntry {
                    envelope: stale.clone(),
                    body: None,
                    reply_later: false,
                }],
                removed_message_ids: Vec::new(),
            })
            .await
            .expect("index stale envelope");
        let fresh = Envelope {
            subject: "freshword subject".into(),
            ..stale
        };
        state
            .store
            .upsert_envelope(&fresh)
            .await
            .expect("insert envelope");
        state
            .store
            .mark_search_reindex_pending(std::slice::from_ref(&fresh.id))
            .await
            .expect("mark pending");

        spawn_startup_maintenance(state.clone())
            .await
            .expect("join maintenance task");

        let hits = |query: &'static str| {
            let state = state.clone();
            async move {
                state
                    .search
                    .search(query, 10, 0, mxr_core::types::SortOrder::DateDesc)
                    .await
                    .expect("search")
                    .results
                    .len()
            }
        };
        assert_eq!(hits("freshword").await, 1);
        assert_eq!(hits("staleword").await, 0);
        assert!(state
            .store
            .list_search_reindex_pending(10)
            .await
            .expect("list pending")
            .is_empty());
    }

    #[tokio::test]
    async fn startup_maintenance_reindexes_without_blocking_ping_requests() {
        let state = Arc::new(AppState::in_memory().await.expect("state"));
        let envelope = Envelope {
            id: MessageId::new(),
            account_id: state.default_account_id(),
            provider_id: "provider-msg-1".into(),
            thread_id: ThreadId::new(),
            message_id_header: Some("<msg-1@example.com>".into()),
            in_reply_to: None,
            references: Vec::new(),
            from: Address {
                name: Some("Sender".into()),
                email: "sender@example.com".into(),
            },
            to: vec![Address {
                name: Some("User".into()),
                email: "user@example.com".into(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "startup reindex subject".into(),
            date: Utc::now(),
            flags: MessageFlags::empty(),
            snippet: "startup reindex snippet".into(),
            has_attachments: false,
            size_bytes: 128,
            unsubscribe: UnsubscribeMethod::None,
            link_count: 0,
            body_word_count: 0,
            label_provider_ids: Vec::new(),
            keywords: std::collections::BTreeSet::new(),
        };

        state
            .store
            .upsert_envelope(&envelope)
            .await
            .expect("insert envelope");
        assert!(state
            .search
            .search("startup", 10, 0, mxr_core::types::SortOrder::DateDesc)
            .await
            .expect("empty search")
            .results
            .is_empty());

        let maintenance = spawn_startup_maintenance(state.clone());
        let ping = handle_request(
            &state,
            &IpcMessage {
                expected_workspace: None,
                id: 1,
                source: ::mxr_protocol::ClientKind::default(),
                payload: IpcPayload::Request(Request::Ping),
            },
        )
        .await;

        match ping.payload {
            IpcPayload::Response(Response::Ok { .. }) => {}
            other => panic!("expected ping response, got {other:?}"),
        }

        maintenance.await.expect("join maintenance task");

        let results = state
            .search
            .search("startup", 10, 0, mxr_core::types::SortOrder::DateDesc)
            .await
            .expect("search after reindex");
        assert_eq!(results.results.len(), 1);
    }

    #[tokio::test]
    async fn a_short_index_that_sync_fills_before_maintenance_ends_ready() {
        let state = Arc::new(AppState::in_memory().await.expect("state"));
        state
            .sync_engine
            .sync_account(state.default_provider().as_ref())
            .await
            .unwrap();
        state.search.mark_incomplete();
        assert_eq!(
            state.search.availability(),
            mxr_search::IndexAvailability::Incomplete
        );

        run_startup_maintenance(state.clone()).await.unwrap();

        assert!(matches!(
            state.search.availability(),
            mxr_search::IndexAvailability::Ready { .. }
        ));
    }

    #[tokio::test]
    async fn fake_only_profile_rejects_cached_non_fake_account_in_store() {
        let mut config = mxr_config::MxrConfig::default();
        config.accounts.insert(
            "synthetic".into(),
            mxr_config::AccountConfig {
                name: "Synthetic".into(),
                email: "synthetic@example.com".into(),
                enabled: true,
                sync: Some(mxr_config::SyncProviderConfig::Fake),
                send: Some(mxr_config::SendProviderConfig::Fake),
                color: None,
                tag: None,
            },
        );
        let (state, _) = AppState::in_memory_with_fake_config(config)
            .await
            .expect("state");
        assert!(state.is_fake_only_profile().await);

        let disabled_cached_real = mxr_core::Account {
            id: mxr_core::AccountId::from_provider_id("gmail", "retained@example.com"),
            name: "Retained".into(),
            email: "retained@example.com".into(),
            sync_backend: Some(mxr_core::types::BackendRef {
                provider_kind: mxr_core::types::ProviderKind::Gmail,
                config_key: "retained".into(),
            }),
            send_backend: Some(mxr_core::types::BackendRef {
                provider_kind: mxr_core::types::ProviderKind::Gmail,
                config_key: "retained".into(),
            }),
            enabled: false,
        };
        state
            .store
            .insert_account(&disabled_cached_real)
            .await
            .expect("insert disabled cached real account");
        assert!(!state.is_fake_only_profile().await);

        state
            .store
            .set_account_enabled(&disabled_cached_real.id, true)
            .await
            .expect("enable cached real account");
        assert!(!state.is_fake_only_profile().await);

        let mut real_cfg = mxr_config::MxrConfig::default();
        assert!(!crate::state::config_is_fake_only(&real_cfg));
        real_cfg.accounts.insert(
            "work".into(),
            mxr_config::AccountConfig {
                name: "Work".into(),
                email: "work@example.com".into(),
                enabled: true,
                sync: Some(mxr_config::SyncProviderConfig::Fake),
                send: Some(mxr_config::SendProviderConfig::Gmail),
                color: None,
                tag: None,
            },
        );
        assert!(!crate::state::config_is_fake_only(&real_cfg));
    }
}

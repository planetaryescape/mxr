use crate::attachment_transfer::DownloadedAttachment;
use crate::connection::{ClientError, IpcConnection};
use crate::error::Error;
use crate::ops::{self, Command, Operation};
use crate::selected_daemon::{BuildCheck, SelectedDaemonTarget};
use crate::types::{
    ArchiveIdentityData, ArchiveOperationData, ArchiveWorkspaceData, AttachmentId, ClientKind,
    DaemonEvent, Draft, DraftAttachment, JobData, JobStatusData, MessageId, MutationCommand,
    RemoteCapability, Reply,
};
use crate::ArchiveJournal;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot};

mod launch;
mod pool;
mod worker;

pub use launch::Launch;
use pool::ReadPool;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
const EVENT_BUFFER: usize = 1024;
const JOB_POLL: Duration = Duration::from_millis(250);
const ARCHIVE_POLL: Duration = Duration::from_millis(50);

/// The state of the session's connection.
#[derive(Debug, Clone)]
pub enum ConnectionState {
    /// The saved connection changed. The session has ended.
    SelectionChanged,
    Connecting,
    Connected,
    /// The connection is down and the session is trying again.
    Reconnecting {
        /// When the connection was lost. Every failed attempt of one outage
        /// reports the same time.
        since: std::time::Instant,
        reason: String,
    },
}

/// Something the session or the daemon reports without being asked.
#[derive(Debug, Clone)]
pub enum Event {
    Connection(ConnectionState),
    /// The session learned which workspace it belongs to.
    Workspace(ArchiveWorkspaceData),
    /// The daemon reported a change. Changes that happen while disconnected
    /// are not repeated: read your views again after
    /// [`ConnectionState::Connected`].
    Daemon(Box<DaemonEvent>),
    /// This stream fell behind and dropped this many events. Read your views
    /// again.
    Lagged(u64),
}

/// The session's events, from the moment the stream was made.
pub struct Events(broadcast::Receiver<Event>);

impl Events {
    /// The next event, or `None` when the session has ended.
    pub async fn next(&mut self) -> Option<Event> {
        match self.0.recv().await {
            Ok(event) => Some(event),
            Err(broadcast::error::RecvError::Lagged(missed)) => Some(Event::Lagged(missed)),
            Err(broadcast::error::RecvError::Closed) => None,
        }
    }
}

type EventHandler = Arc<dyn Fn(Event) + Send + Sync>;

/// How to open a session. Made by [`Mxr::builder`].
#[derive(Clone)]
pub struct Builder {
    daemon: Option<SelectedDaemonTarget>,
    client: ClientKind,
    launch: Launch,
    timeout: Option<Duration>,
    local_reads_only: bool,
    read_concurrency: usize,
    on_event: Option<EventHandler>,
}

impl Builder {
    /// Connect to this daemon instead of the one the mxr configuration
    /// selects.
    #[must_use]
    pub fn daemon(mut self, daemon: impl Into<SelectedDaemonTarget>) -> Self {
        self.daemon = Some(daemon.into());
        self
    }

    /// Say what kind of client this is. The daemon records it and applies the
    /// matching access profile. The default is [`ClientKind::Human`].
    #[must_use]
    pub fn client(mut self, client: ClientKind) -> Self {
        self.client = client;
        self
    }

    /// Decide what happens when no local daemon runs. The default is
    /// [`Launch::Never`].
    #[must_use]
    pub fn launch(mut self, launch: Launch) -> Self {
        self.launch = launch;
        self
    }

    /// Limit how long one call may take. `None` waits without limit. The
    /// default is 60 seconds.
    #[must_use]
    pub fn timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Make the daemon refuse everything except reads from its local store.
    #[must_use]
    pub fn local_reads_only(mut self) -> Self {
        self.local_reads_only = true;
        self
    }

    /// Allow up to `count` safe read operations to run concurrently on pooled
    /// daemon connections. Mutations still run in order on the primary
    /// connection. The default is `1`.
    #[must_use]
    pub fn read_concurrency(mut self, count: usize) -> Self {
        self.read_concurrency = count.max(1);
        self
    }

    /// Call `handler` with each event, in order and before the call that caused
    /// it returns. It runs on the session's own task, so it must not block.
    #[must_use]
    pub fn on_event(mut self, handler: impl Fn(Event) + Send + Sync + 'static) -> Self {
        self.on_event = Some(Arc::new(handler));
        self
    }

    /// Connect once and return the session, or the reason it failed.
    pub async fn connect(self) -> Result<Mxr, Error> {
        let read_concurrency = self.read_concurrency;
        let (shared, link) = self.prepare()?;
        shared.emit(Event::Connection(ConnectionState::Connecting));
        let connection = link.open().await?;
        let connection = link.greet(&shared, connection).await;
        Ok(Mxr::start(shared, link, Some(connection), read_concurrency))
    }

    /// Return the session at once and connect in the background, trying until
    /// it works. Calls fail with [`Error::Unavailable`] until then.
    pub fn open(self) -> Result<Mxr, Error> {
        let read_concurrency = self.read_concurrency;
        let (shared, link) = self.prepare()?;
        shared.emit(Event::Connection(ConnectionState::Connecting));
        Ok(Mxr::start(shared, link, None, read_concurrency))
    }

    fn prepare(self) -> Result<(Arc<Shared>, Arc<Link>), Error> {
        let daemon = match self.daemon {
            Some(daemon) => daemon,
            None => SelectedDaemonTarget::resolve(mxr_config::socket_path(), || {
                mxr_config::resolve_daemon_token(false).map_err(std::io::Error::other)
            })?,
        };
        let shared = Arc::new(Shared::new(self.on_event));
        let link = Arc::new(Link {
            daemon,
            client: self.client,
            launch: self.launch,
            timeout: self.timeout,
            local_reads_only: self.local_reads_only,
        });
        Ok((shared, link))
    }
}

/// A session with the mxr daemon.
///
/// Calls run one at a time, in order. Use [`Mxr::call_dedicated`] for a slow
/// call that must not hold up the rest.
#[derive(Clone)]
pub struct Mxr {
    calls: mpsc::UnboundedSender<Call>,
    shared: Arc<Shared>,
    link: Option<Arc<Link>>,
    pool: Option<Arc<ReadPool>>,
    workspace: Option<ArchiveWorkspaceData>,
}

impl Mxr {
    /// Connect to the daemon the mxr configuration selects.
    pub async fn connect() -> Result<Self, Error> {
        Self::builder().connect().await
    }

    pub fn builder() -> Builder {
        Builder {
            daemon: None,
            client: ClientKind::Human,
            launch: Launch::Never,
            timeout: Some(DEFAULT_TIMEOUT),
            local_reads_only: false,
            read_concurrency: 1,
            on_event: None,
        }
    }

    fn start(
        shared: Arc<Shared>,
        link: Arc<Link>,
        connection: Option<IpcConnection>,
        read_concurrency: usize,
    ) -> Self {
        let (calls, queue) = mpsc::unbounded_channel();
        let pool = (read_concurrency > 1 && link.daemon.supports_pooled_reads())
            .then(|| Arc::new(ReadPool::new(link.clone(), read_concurrency)));
        tokio::spawn(worker::run(
            link.clone(),
            shared.clone(),
            pool.clone(),
            connection,
            queue,
        ));
        Self {
            calls,
            shared,
            link: Some(link),
            pool,
            workspace: None,
        }
    }

    #[cfg(any(test, feature = "test-util"))]
    pub(crate) fn scripted() -> (Self, mpsc::UnboundedReceiver<Call>, Arc<Shared>) {
        let (calls, queue) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared::new(None));
        let session = Self {
            calls,
            shared: shared.clone(),
            link: None,
            pool: None,
            workspace: None,
        };
        (session, queue, shared)
    }

    /// Run one operation, or a [`Command`] an app queued earlier.
    pub async fn call<O: Operation>(&self, operation: O) -> Result<O::Output, Error> {
        let answer = self
            .submit(Work::Command(Box::new(operation.into())))
            .await?;
        O::decode(answer.reply()?)
    }

    /// Run one operation on its own connection, with no time limit, so a slow
    /// one does not hold up the session. Dropping the future closes that
    /// connection.
    pub async fn call_dedicated<O: Operation>(&self, operation: O) -> Result<O::Output, Error> {
        let Some(link) = &self.link else {
            return self.call(operation).await;
        };
        let workspace = self.workspace().ok_or_else(|| Error::NoWorkspace {
            message: "This native session has no original workspace owner; reopen the client before continuing".into(),
        })?;
        let mut connection = link.open().await?;
        let work = Work::Command(Box::new(operation.into()));
        let answer = link
            .perform(&mut connection, &work, Some(&workspace), |_| {})
            .await?;
        O::decode(answer.reply()?)
    }

    /// The same session, limited to one workspace. Its calls fail if the daemon
    /// no longer serves that workspace, so stored work cannot reach a different
    /// mailbox.
    #[must_use]
    pub fn for_workspace(&self, workspace: ArchiveWorkspaceData) -> Self {
        Self {
            workspace: Some(workspace),
            ..self.clone()
        }
    }

    /// The workspace this session belongs to. `None` before the first
    /// connection, or when the daemon cannot say.
    pub fn workspace(&self) -> Option<ArchiveWorkspaceData> {
        self.workspace
            .clone()
            .or_else(|| self.shared.lock().workspace.clone())
    }

    /// Whether the daemon runs on another machine.
    pub fn is_remote(&self) -> bool {
        self.link
            .as_ref()
            .is_some_and(|link| link.daemon.is_remote())
    }

    /// What a paired remote host lets this client do. `None` when the daemon is
    /// not a paired remote host, which means there is no such limit.
    pub fn remote_capabilities(&self) -> Option<Vec<RemoteCapability>> {
        self.shared.lock().remote_capabilities.clone()
    }

    /// Events from now on.
    pub fn events(&self) -> Events {
        Events(self.shared.events.subscribe())
    }

    /// Copy an attachment to `destination` and check its content. An existing
    /// file stays unless `replace_existing` is true.
    pub async fn download_attachment(
        &self,
        message_id: MessageId,
        attachment_id: AttachmentId,
        destination: impl Into<PathBuf>,
        replace_existing: bool,
    ) -> Result<DownloadedAttachment, Error> {
        let work = Work::Download {
            message_id,
            attachment_id,
            destination: destination.into(),
            replace_existing,
        };
        match self.submit(work).await? {
            Answer::Downloaded(file) => Ok(file),
            _ => Err(Error::UnexpectedReply {
                operation: "download_attachment",
            }),
        }
    }

    /// Upload `bytes` as an attachment of a saved draft.
    pub async fn upload_attachment(
        &self,
        draft: Draft,
        filename: impl Into<String>,
        mime_type: impl Into<String>,
        bytes: Vec<u8>,
    ) -> Result<DraftAttachment, Error> {
        let work = Work::Upload {
            draft: Box::new(draft),
            filename: filename.into(),
            mime_type: mime_type.into(),
            bytes,
        };
        match self.submit(work).await? {
            Answer::Uploaded(attachment) => Ok(*attachment),
            _ => Err(Error::UnexpectedReply {
                operation: "upload_attachment",
            }),
        }
    }

    /// Plan an archive that can be recovered after a crash. Nothing changes
    /// until [`Mxr::submit_archive`].
    pub async fn preview_archive(
        &self,
        journal: &ArchiveJournal,
        message_ids: Vec<MessageId>,
    ) -> Result<ArchiveOperationData, Error> {
        let workspace = self.workspace().ok_or_else(|| Error::NoWorkspace {
            message: "Archive preview has no original workspace owner; reopen the client before continuing".into(),
        })?;
        let identity = journal.identity(workspace).map_err(Error::local)?;
        let mutation = MutationCommand::Archive { message_ids };
        let operation = self
            .call(ops::PreviewArchive::new(identity, mutation))
            .await?;
        journal.retain(&operation).map_err(Error::local)?;
        Ok(operation)
    }

    /// Start a previewed archive. Submitting the same operation again does not
    /// archive twice.
    pub async fn submit_archive(
        &self,
        journal: &ArchiveJournal,
        operation_id: &str,
    ) -> Result<ArchiveOperationData, Error> {
        let retained = journal.load(operation_id).map_err(Error::local)?;
        let message_ids = retained
            .items
            .iter()
            .map(|item| item.message_id.clone())
            .collect();
        self.call(ops::SubmitArchive::new(
            retained.identity,
            retained.review_id,
            MutationCommand::Archive { message_ids },
        ))
        .await
    }

    /// Wait until a submitted archive is finished.
    pub async fn wait_for_archive(
        &self,
        identity: ArchiveIdentityData,
    ) -> Result<ArchiveOperationData, Error> {
        loop {
            let operation = self
                .call(ops::GetArchiveOperation::new(identity.clone()))
                .await?;
            if !operation.running {
                return Ok(operation);
            }
            tokio::time::sleep(ARCHIVE_POLL).await;
        }
    }

    /// Wait until a daemon job is finished. A job that failed is still `Ok`:
    /// read its status and error.
    pub async fn wait_for_job(&self, job_id: impl Into<String>) -> Result<JobData, Error> {
        let job_id = job_id.into();
        loop {
            let job = self.call(ops::GetJob::new(job_id.clone())).await?;
            if !matches!(job.status, JobStatusData::Queued | JobStatusData::Running) {
                return Ok(job);
            }
            tokio::time::sleep(JOB_POLL).await;
        }
    }

    async fn submit(&self, work: Work) -> Result<Answer, Error> {
        if let Some(pool) = &self.pool {
            if worker::may_repeat(&work) && self.shared.is_connected() {
                let retry_work = work.clone_read();
                if let Some(result) = pool.call(self.workspace(), work).await {
                    match result {
                        Err(error) if error.lost_connection() => {
                            if let Some(retry_work) = retry_work {
                                return self.submit_primary(retry_work).await;
                            }
                            return Err(error);
                        }
                        other => return other,
                    }
                }
                if let Some(retry_work) = retry_work {
                    return self.submit_primary(retry_work).await;
                }
                return Err(Error::SessionEnded);
            }
        }
        self.submit_primary(work).await
    }

    async fn submit_primary(&self, work: Work) -> Result<Answer, Error> {
        let (reply, answer) = oneshot::channel();
        self.calls
            .send(Call {
                workspace: self.workspace(),
                work,
                reply,
            })
            .map_err(|_| Error::SessionEnded)?;
        answer.await.map_err(|_| Error::SessionEnded)?
    }
}

pub(crate) struct Call {
    pub(crate) workspace: Option<ArchiveWorkspaceData>,
    pub(crate) work: Work,
    pub(crate) reply: oneshot::Sender<Result<Answer, Error>>,
}

pub(crate) enum Work {
    Command(Box<Command>),
    Download {
        message_id: MessageId,
        attachment_id: AttachmentId,
        destination: PathBuf,
        replace_existing: bool,
    },
    Upload {
        draft: Box<Draft>,
        filename: String,
        mime_type: String,
        bytes: Vec<u8>,
    },
}

impl Work {
    fn clone_read(&self) -> Option<Self> {
        match self {
            Self::Command(command) => Some(Self::Command(command.clone())),
            Self::Download { .. } | Self::Upload { .. } => None,
        }
    }
}

pub(crate) enum Answer {
    Reply(Box<Reply>),
    Downloaded(DownloadedAttachment),
    Uploaded(Box<DraftAttachment>),
}

impl Answer {
    fn reply(self) -> Result<Reply, Error> {
        match self {
            Self::Reply(reply) => Ok(*reply),
            _ => Err(Error::UnexpectedReply { operation: "call" }),
        }
    }
}

#[derive(Default)]
struct Known {
    workspace: Option<ArchiveWorkspaceData>,
    remote_capabilities: Option<Vec<RemoteCapability>>,
}

pub(crate) struct Shared {
    known: Mutex<Known>,
    connected: AtomicBool,
    events: broadcast::Sender<Event>,
    on_event: Option<EventHandler>,
}

impl Shared {
    fn new(on_event: Option<EventHandler>) -> Self {
        Self {
            known: Mutex::default(),
            connected: AtomicBool::new(false),
            events: broadcast::channel(EVENT_BUFFER).0,
            on_event,
        }
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    pub(crate) fn set_connected(&self, connected: bool) {
        self.connected.store(connected, Ordering::Release);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(any(test, feature = "test-util"))]
    pub(crate) fn set_workspace(&self, workspace: ArchiveWorkspaceData) {
        self.lock().workspace = Some(workspace);
    }

    pub(crate) fn emit(&self, event: Event) {
        if let Some(handler) = &self.on_event {
            handler(event.clone());
        }
        let _ = self.events.send(event);
    }

    fn emit_daemon(&self, event: DaemonEvent) {
        self.emit(Event::Daemon(Box::new(event)));
    }
}

struct Link {
    daemon: SelectedDaemonTarget,
    client: ClientKind,
    launch: Launch,
    timeout: Option<Duration>,
    local_reads_only: bool,
}

impl Link {
    fn build_check(&self) -> BuildCheck {
        match self.launch {
            Launch::ThisProgram => BuildCheck::SameProgram,
            Launch::Never | Launch::Program(_) => BuildCheck::Protocol,
        }
    }

    async fn connect(&self) -> Result<IpcConnection, ClientError> {
        let mut connection = self.daemon.open(self.client, self.build_check()).await?;
        if self.local_reads_only {
            connection.restrict_to_local_reads().await?;
        }
        Ok(connection)
    }

    async fn selection_changed(&self) -> bool {
        matches!(self.daemon.selection_is_current().await, Ok(false))
    }

    /// Learn whose mailbox this is, then report the connection.
    async fn greet(&self, shared: &Shared, mut connection: IpcConnection) -> IpcConnection {
        let captured = bounded(
            Some(self.timeout.unwrap_or(DEFAULT_TIMEOUT)),
            connection.capture_workspace_with_events(|event| shared.emit_daemon(event)),
        )
        .await;
        match captured {
            Ok(workspace) => {
                shared.lock().workspace = Some(workspace.clone());
                shared.emit(Event::Workspace(workspace));
            }
            Err(error) => tracing::debug!(%error, "daemon did not identify its workspace"),
        }
        self.connected(shared, &connection);
        connection
    }

    fn connected(&self, shared: &Shared, connection: &IpcConnection) {
        shared.lock().remote_capabilities = connection.is_paired_remote().then(|| {
            connection
                .remote_capabilities()
                .unwrap_or_default()
                .to_vec()
        });
        shared.set_connected(true);
        shared.emit(Event::Connection(ConnectionState::Connected));
    }

    async fn command(
        &self,
        connection: &mut IpcConnection,
        command: &Command,
        workspace: Option<&ArchiveWorkspaceData>,
        on_event: impl Fn(DaemonEvent),
    ) -> Result<Answer, Error> {
        if let Command::SystemMailboxCounts(ops::SystemMailboxCounts { account_id }) = command {
            let mailboxes = connection
                .system_mailbox_counts(account_id.clone(), || self.connect())
                .await?
                .ok_or_else(|| Error::Daemon {
                    message: "This daemon does not provide system mailbox counts".into(),
                    kind: crate::types::IpcErrorKind::Unsupported,
                    code: "unsupported".into(),
                    retryable: false,
                    details: None,
                })?;
            return Ok(Answer::Reply(Box::new(Reply::SystemMailboxCounts {
                mailboxes,
            })));
        }
        if workspace.is_none() && matches!(command, Command::GetArchiveWorkspace(_)) {
            return Err(Error::NoWorkspace {
                message: "This native session has no original workspace owner. Preserve retained work and explicitly reopen the client to review the selected workspace.".into(),
            });
        }
        let response = connection
            .request_response_owned(command.clone().into(), workspace, on_event, None)
            .await?;
        let reply = crate::connection::into_data(response)?;
        Ok(Answer::Reply(Box::new(reply)))
    }

    async fn perform(
        &self,
        connection: &mut IpcConnection,
        work: &Work,
        workspace: Option<&ArchiveWorkspaceData>,
        on_event: impl Fn(DaemonEvent),
    ) -> Result<Answer, Error> {
        match work {
            Work::Command(command) => self.command(connection, command, workspace, on_event).await,
            Work::Download {
                message_id,
                attachment_id,
                destination,
                replace_existing,
            } => {
                self.verify(connection, workspace, on_event).await?;
                let file = crate::attachment_transfer::download_attachment_to(
                    connection,
                    message_id,
                    attachment_id,
                    Path::new(destination),
                    *replace_existing,
                )
                .await?;
                Ok(Answer::Downloaded(file))
            }
            Work::Upload {
                draft,
                filename,
                mime_type,
                bytes,
            } => {
                let attachment = connection
                    .upload_draft_attachment_bytes_owned(
                        draft,
                        filename.clone(),
                        mime_type.clone(),
                        bytes,
                        workspace,
                    )
                    .await?;
                Ok(Answer::Uploaded(Box::new(attachment)))
            }
        }
    }

    async fn verify(
        &self,
        connection: &mut IpcConnection,
        workspace: Option<&ArchiveWorkspaceData>,
        on_event: impl Fn(DaemonEvent),
    ) -> Result<(), Error> {
        let workspace = workspace.ok_or_else(|| Error::NoWorkspace {
            message: "Attachment transfer has no original workspace owner; reopen the client before continuing".into(),
        })?;
        connection
            .verify_workspace_with_events(workspace, on_event)
            .await?;
        Ok(())
    }
}

async fn bounded<T, E: Into<Error>>(
    limit: Option<Duration>,
    work: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, Error> {
    match limit {
        Some(after) => tokio::time::timeout(after, work)
            .await
            .map_err(|_| Error::Timeout { after })?
            .map_err(Into::into),
        None => work.await.map_err(Into::into),
    }
}

#[cfg(test)]
mod tests;

//! Shared IPC client for the mxr daemon.
//!
//! Every mxr client — the CLI/daemon-internal `IpcClient`, the TUI worker, the
//! web bridge, and the MCP server — needs the same three things: open the
//! daemon's Unix socket, send a length-delimited [`Request`] frame, and read
//! the correlated [`Response`] while forwarding any interleaved
//! [`DaemonEvent`]s. This crate is the single implementation of that
//! mechanism. Reconnect loops, autostart, retry classification, and per-client
//! error shaping stay *policy* owned by each consumer; this crate only owns the
//! connection.
//!
//! The byte stream is abstracted behind [`mxr_transport::Connector`]
//! (phase 4): [`IpcConnection::connect_with`] takes any connector, while
//! [`IpcConnection::connect`] keeps the path-based Unix-socket entry point every
//! consumer already calls (it builds a [`mxr_transport::UnixConnector`]
//! internally). The connection holds a [`mxr_transport::BoxedIo`], so the same
//! client speaks to the daemon over any transport.
//!
//! ```no_run
//! # async fn demo() -> Result<(), mxr_client::ClientError> {
//! use mxr_client::IpcConnection;
//! use mxr_protocol::{ClientKind, Request};
//! use std::path::Path;
//!
//! let mut conn = IpcConnection::connect(Path::new("/tmp/mxr.sock"), ClientKind::Cli).await?;
//! let data = conn.request(Request::Ping).await?;
//! # let _ = data;
//! # Ok(())
//! # }
//! ```

pub mod daemon_process;
pub mod process_probe;
pub mod remote_connection;
mod request_timeout;
pub use request_timeout::cli_request_timeout;
pub mod selected_daemon;
mod selection_recovery;
pub use selected_daemon::SelectedDaemonTarget;
mod archive;
pub use archive::ArchiveJournal;
mod attachment_transfer;
mod draft_attachment_upload;
pub use attachment_transfer::{download_attachment_to, DownloadedAttachment};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use mxr_protocol::{
    ClientKind, DaemonEvent, IpcCodec, IpcErrorKind, IpcMessage, IpcPayload, Request, Response,
    ResponseData,
};
use mxr_transport::{BoxedIo, Connector, TransportError, UnixConnector};
use tokio_util::codec::Framed;

pub use mxr_transport::{TransportAddr, DECLARATION_PIPELINING_HEADER};

#[cfg(feature = "standalone-dev")]
static STANDALONE_DEV_CLIENT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "standalone-dev")]
pub fn enable_standalone_dev_client() {
    STANDALONE_DEV_CLIENT.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(feature = "standalone-dev")]
pub fn verify_standalone_dev_profile() -> Result<(), ClientError> {
    let identity_path = crate::daemon_process::daemon_identity_file_path();
    let record = crate::daemon_process::read_daemon_identity_file();
    validate_standalone_dev_profile_record(record.as_ref(), &identity_path).map(|_| ())
}

fn standalone_dev_client_enabled() -> bool {
    #[cfg(feature = "standalone-dev")]
    {
        STANDALONE_DEV_CLIENT.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(feature = "standalone-dev"))]
    {
        false
    }
}

/// Whether a client may start a local daemon when its selected Unix socket is
/// unavailable. Supervised installations set this to `off` so only their
/// service manager owns daemon creation and replacement.
pub fn daemon_autostart_enabled() -> bool {
    !standalone_dev_client_enabled()
        && daemon_autostart_enabled_for(std::env::var("MXR_DAEMON_AUTOSTART").ok().as_deref())
        && matches!(mxr_config::hosting_daemon_desired_stopped(), Ok(false))
}

fn daemon_autostart_enabled_for(value: Option<&str>) -> bool {
    !value.is_some_and(|value| value.eq_ignore_ascii_case("off"))
}

/// Remediation shared by clients that cannot reach a daemon while autostart
/// is disabled.
pub fn daemon_autostart_disabled_message() -> &'static str {
    if !daemon_autostart_enabled_for(std::env::var("MXR_DAEMON_AUTOSTART").ok().as_deref()) {
        return "MXR_DAEMON_AUTOSTART=off and no compatible daemon is available; check the service manager and its logs, then restart the supervised service";
    }
    match mxr_config::hosting_daemon_desired_stopped() {
        Ok(true) => "This hosted daemon was explicitly stopped. Run mxr serve start --confirm or explicitly run mxr daemon; client reconnects cannot reverse the stopped state",
        Err(_) => "Hosting desired state is invalid; inspect hosting.json before starting the daemon",
        Ok(false) => "No compatible daemon is available; inspect the selected local profile or its service manager and start it explicitly",
    }
}

/// Build identity used by the daemon and clients that must leave a supervised
/// daemon untouched. The executable path and file metadata distinguish local
/// builds that share a package version.
pub fn current_daemon_build_id() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let Ok(exe) = std::env::current_exe() else {
        return format!("{version}:unknown");
    };
    daemon_build_id_for(exe)
}

pub fn daemon_build_id_for(exe: std::path::PathBuf) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let path = std::fs::canonicalize(&exe).unwrap_or(exe);
    let Ok(meta) = std::fs::metadata(&path) else {
        return format!("{version}:{}", path.display());
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_secs());
    format!("{version}:{}:{}:{modified}", path.display(), meta.len())
}

/// Whether the reported daemon identity exactly matches this running binary.
pub fn daemon_matches_current_binary(
    protocol_version: u32,
    daemon_version: Option<&str>,
    daemon_build_id: Option<&str>,
) -> bool {
    protocol_version == mxr_protocol::IPC_PROTOCOL_VERSION
        && daemon_version == Some(env!("CARGO_PKG_VERSION"))
        && daemon_build_id == Some(current_daemon_build_id().as_str())
}

/// The build a running daemon reports: enough to decide whether it matches
/// this binary, without the store reads a full status costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonIdentity {
    pub protocol_version: u32,
    pub daemon_version: Option<String>,
    pub daemon_build_id: Option<String>,
    pub daemon_pid: Option<u32>,
}

impl DaemonIdentity {
    /// Reads the identity from either a `DaemonIdentity` or a full `Status` reply.
    pub fn from_response(data: ResponseData) -> Option<Self> {
        match data {
            ResponseData::DaemonIdentity {
                protocol_version,
                daemon_version,
                daemon_build_id,
                daemon_pid,
            } => Some(Self {
                protocol_version,
                daemon_version: Some(daemon_version),
                daemon_build_id: Some(daemon_build_id),
                daemon_pid: Some(daemon_pid),
            }),
            ResponseData::Status {
                protocol_version,
                daemon_version,
                daemon_build_id,
                daemon_pid,
                ..
            } => Some(Self {
                protocol_version,
                daemon_version,
                daemon_build_id,
                daemon_pid,
            }),
            _ => None,
        }
    }

    pub fn matches_current_binary(&self) -> bool {
        daemon_matches_current_binary(
            self.protocol_version,
            self.daemon_version.as_deref(),
            self.daemon_build_id.as_deref(),
        )
    }

    pub fn matches_protocol_and_version(&self) -> bool {
        self.protocol_version == mxr_protocol::IPC_PROTOCOL_VERSION
            && self.daemon_version.as_deref() == Some(env!("CARGO_PKG_VERSION"))
    }
}

/// Resolve `MXR_DAEMON_ADDR` to a Unix socket path for unix-only clients. Thin
/// wrapper over [`TransportAddr::resolve_unix_socket`] so callers depend only on
/// `mxr-client`.
pub fn resolve_unix_socket(
    default_socket: std::path::PathBuf,
) -> Result<std::path::PathBuf, TransportError> {
    TransportAddr::resolve_unix_socket(default_socket)
}

/// One vocabulary for every way a daemon exchange can fail.
///
/// Consumers map these onto their own error surfaces (the TUI's retry
/// classifier, the bridge's HTTP status mapping, the CLI's `anyhow` messages)
/// but the failure *classes* are shared: a connect failure, a socket I/O or
/// framing error, a kinded daemon-side error, a timeout, or a clean close.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// Establishing the connection to the daemon socket failed.
    #[error("cannot connect to daemon at {path}: {source}")]
    Connect {
        /// The socket path that could not be reached.
        path: PathBuf,
        /// The underlying connect error (its [`std::io::ErrorKind`] drives
        /// autostart decisions in policy code).
        #[source]
        source: std::io::Error,
    },

    /// An I/O or framing error occurred sending or receiving a frame. The
    /// [`IpcCodec`] surfaces a malformed/undecodable frame as
    /// [`std::io::ErrorKind::InvalidData`], so protocol-version mismatches
    /// arrive here too.
    #[error("{0}")]
    Io(#[from] std::io::Error),

    /// The daemon answered with a [`Response::Error`]. Only produced by the
    /// [`IpcConnection::request`] / [`IpcConnection::request_with_events`]
    /// helpers that unwrap to [`ResponseData`]; callers wanting the error
    /// response verbatim use [`IpcConnection::request_response`].
    #[error("{message}")]
    Daemon {
        /// Human-readable daemon error message.
        message: String,
        /// Machine-readable failure class.
        kind: IpcErrorKind,
        /// Whether the daemon flagged the failure as retryable.
        retryable: bool,
        code: String,
        details: Option<serde_json::Value>,
    },

    /// A frame arrived that does not correlate to the in-flight request: a
    /// `Response` carrying a different id, or a non-response frame. This is
    /// fail-fast — at this point the framed stream is out of step with the
    /// request/response sequence, so the connection is unusable. Consumers that
    /// historically skipped such frames now surface this (a documented, and in
    /// practice unreachable, deviation); each maps it back onto its own error
    /// surface via the `frame_id`/`expected_id`/`is_response` fields.
    #[error("unexpected IPC frame (id {frame_id}) while awaiting response {expected_id}")]
    UnexpectedFrame {
        /// Id carried by the rogue frame.
        frame_id: u64,
        /// Id of the request still awaiting its response.
        expected_id: u64,
        /// True when the rogue frame was itself a `Response` (wrong id); false
        /// for a non-response frame.
        is_response: bool,
    },

    /// The request exceeded its configured timeout without a response.
    #[error("IPC request timed out after {} seconds", .0.as_secs())]
    Timeout(Duration),

    /// The connection closed before the response arrived.
    #[error("connection closed")]
    Closed,

    /// A supervised daemon answered its status request with a build or
    /// protocol that is not this binary's. Typed so the CLI can exit as
    /// `daemon_incompatible`; the message is the one a plain I/O error carried.
    #[error("{message}")]
    DaemonIncompatible {
        /// Human-readable reason, including the supervised socket path.
        message: String,
    },

    /// A [`Connector`] failed to establish the connection. Produced by
    /// [`IpcConnection::connect_with`]; the path-based [`IpcConnection::connect`]
    /// re-maps a connect failure onto the historical [`ClientError::Connect`]
    /// shape so its consumers keep matching on `{ path, source }`.
    #[error("{0}")]
    Transport(#[from] TransportError),
}

/// A single framed connection to the daemon over its Unix socket.
///
/// Requests sent on one connection are correlated to their responses by an
/// internal monotonic id; interleaved [`DaemonEvent`] frames (id `0`) are
/// surfaced to the caller's callback or via [`Self::next_event`]. A connection
/// carries exactly one in-flight request at a time — the model every mxr client
/// already uses.
pub struct IpcConnection {
    framed: Framed<BoxedIo, IpcCodec>,
    next_id: AtomicU64,
    source: ClientKind,
    default_timeout: Option<Duration>,
    attachment_transfer_supported: Option<bool>,
    system_mailbox_counts_unsupported: bool,
    selected_remote: bool,
    preview_attachment_declarations:
        std::collections::HashMap<mxr_core::DraftId, Vec<mxr_core::DraftAttachment>>,
    remote_workspace: Option<mxr_protocol::ArchiveWorkspaceData>,
    remote_registration_identity: Option<(String, String)>,
    remote_capabilities: Option<Vec<mxr_core::RemoteCapability>>,
    selection_generation: Option<u64>,
    remote_admission: Option<(String, mxr_core::RemoteSecret)>,
    pub(crate) remote_shutdown_notice: Option<DaemonEvent>,
    declaration_pending: bool,
    #[cfg(test)]
    standalone_dev_check: Option<Box<dyn Fn() -> Result<(), ClientError> + Send + Sync>>,
    #[cfg(test)]
    selection_state_path: Option<PathBuf>,
    #[cfg(test)]
    selection_poll_interval: Option<Duration>,
}

impl IpcConnection {
    /// Ask for unread/total per system mailbox, tolerating a daemon that does
    /// not know the request.
    ///
    /// A daemon that predates `SystemMailboxCounts` either answers with an
    /// error or cannot decode the variant and drops the connection; the
    /// protocol version is the same on both sides of that change, so there is
    /// nothing to check beforehand. On any failure this reconnects once through
    /// `reconnect` and replaces `self` with the fresh connection BEFORE
    /// returning, so the caller's next request does not run on a dead or
    /// desynchronised connection. The fresh connection remembers the daemon
    /// does not support the request and answers `Ok(None)` without sending it
    /// again. `Ok(None)` means "use the labels' own counts".
    ///
    /// `Err` is only a failed reconnect, which leaves `self` as it was.
    pub async fn system_mailbox_counts<F, Fut>(
        &mut self,
        account_id: Option<mxr_core::AccountId>,
        reconnect: F,
    ) -> Result<Option<Vec<mxr_protocol::SystemMailboxCount>>, ClientError>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<Self, ClientError>>,
    {
        if self.system_mailbox_counts_unsupported {
            return Ok(None);
        }
        let request = Request::SystemMailboxCounts { account_id };
        if let Ok(Response::Ok {
            data: ResponseData::SystemMailboxCounts { mailboxes },
        }) = self.request_response(request, drop_event, None).await
        {
            return Ok(Some(mailboxes));
        }
        let mut fresh = reconnect().await?;
        fresh.system_mailbox_counts_unsupported = true;
        let _ = fresh.retain_draft_attachment_previews_from(self);
        *self = fresh;
        Ok(None)
    }

    pub fn is_paired_remote(&self) -> bool {
        self.remote_registration_identity.is_some()
    }

    pub fn remote_capabilities(&self) -> Option<&[mxr_core::RemoteCapability]> {
        self.remote_capabilities.as_deref()
    }

    pub fn has_remote_capability(&self, capability: mxr_core::RemoteCapability) -> bool {
        if !self.is_paired_remote() {
            return true;
        }
        self.remote_capabilities
            .as_deref()
            .is_some_and(|capabilities| capabilities.contains(&capability))
    }

    /// Carry byte reviews only across reconnection of the same selected session.
    /// A refused replacement leaves the original review intact for another attempt.
    pub fn retain_draft_attachment_previews_from(
        &mut self,
        previous: &mut Self,
    ) -> Result<(), ClientError> {
        if self.selected_remote != previous.selected_remote
            || self.remote_workspace != previous.remote_workspace
            || self.remote_registration_identity != previous.remote_registration_identity
            || self.selection_generation != previous.selection_generation
        {
            return Err(workspace_error(
                "workspace_conflict",
                "Connection changed; reopen and review the draft on its original workspace",
            ));
        }
        for (draft, declarations) in std::mem::take(&mut previous.preview_attachment_declarations) {
            self.preview_attachment_declarations
                .entry(draft)
                .or_insert(declarations);
        }
        Ok(())
    }

    pub(crate) fn with_selection_generation(mut self, generation: u64) -> Self {
        self.selection_generation = Some(generation);
        self
    }

    /// Connect to the daemon at `path`, tagging every request with `source`.
    ///
    /// The `source` tag rides on each [`IpcMessage`] so the daemon's activity
    /// recorder attributes traffic to the right surface — making the class of
    /// bug where a client mislabels itself structurally impossible.
    ///
    /// Builds a [`UnixConnector`] internally and delegates to
    /// [`Self::connect_with`], re-mapping a connect failure onto the historical
    /// [`ClientError::Connect`] shape (its `source.kind()` still drives
    /// autostart decisions in policy code).
    pub async fn connect(path: &Path, source: ClientKind) -> Result<Self, ClientError> {
        Self::connect_with(&UnixConnector::new(path.to_path_buf()), source)
            .await
            .map_err(|error| match error {
                ClientError::Transport(TransportError::Connect {
                    source: io_error, ..
                }) => ClientError::Connect {
                    path: path.to_path_buf(),
                    source: io_error,
                },
                other => other,
            })
    }

    /// Connect to a daemon owned by a service manager and verify its exact
    /// identity before returning a connection that can issue normal requests.
    /// A status failure is actionable and never starts, stops, or replaces the
    /// supervised process.
    pub async fn connect_supervised(path: &Path, source: ClientKind) -> Result<Self, ClientError> {
        let connection = Self::connect(path, source).await?;
        let (mut connection, identity) =
            tokio::time::timeout(Duration::from_secs(5), connection.identify(path, source))
                .await
                .map_err(|_| supervised_connection_error(path, "daemon status request timed out"))?
                .map_err(|error| {
                    supervised_connection_error(
                        path,
                        &format!("daemon status request failed: {error}"),
                    )
                })?;

        let Some(identity) = identity else {
            return Err(supervised_connection_error(
                path,
                "the daemon returned an unexpected response to its status request",
            ));
        };

        if standalone_dev_client_enabled() {
            let daemon_pid = identity.daemon_pid;
            let (record, expected_pid, pid_file, identity_file, actual_started_at) =
                tokio::task::spawn_blocking(move || {
                    (
                        crate::daemon_process::read_daemon_identity_file(),
                        crate::daemon_process::read_daemon_pid_file(),
                        crate::daemon_process::daemon_pid_file_path(),
                        crate::daemon_process::daemon_identity_file_path(),
                        daemon_pid.and_then(crate::process_probe::start_time),
                    )
                })
                .await
                .map_err(|error| {
                    supervised_connection_error(
                        path,
                        &format!("standalone dev identity probe failed: {error}"),
                    )
                })?;
            validate_standalone_dev_identity(
                path,
                &identity,
                expected_pid,
                &pid_file,
                record.as_ref(),
                &identity_file,
                actual_started_at.as_deref(),
            )?;
            let accounts_reply = tokio::time::timeout(
                Duration::from_secs(5),
                connection.request(Request::ListAccounts),
            )
            .await
            .map_err(|_| supervised_connection_error(path, "daemon accounts request timed out"))?
            .map_err(|error| {
                supervised_connection_error(
                    path,
                    &format!("daemon accounts request failed: {error}"),
                )
            })?;
            let ResponseData::Accounts { accounts } = accounts_reply else {
                return Err(supervised_connection_error(
                    path,
                    "the daemon returned an unexpected response to its accounts request",
                ));
            };
            validate_standalone_dev_accounts(path, &accounts)?;
            return Ok(connection);
        }

        match identity {
            identity if identity.matches_current_binary() => Ok(connection),
            DaemonIdentity {
                protocol_version, ..
            } if protocol_version != mxr_protocol::IPC_PROTOCOL_VERSION => {
                Err(ClientError::DaemonIncompatible {
                    message: supervised_message(
                        path,
                        &format!(
                            "the running daemon is incompatible: this client requires IPC protocol {}; local daemon uses {protocol_version}. Upgrade mxr and restart the local daemon through its service manager",
                            mxr_protocol::IPC_PROTOCOL_VERSION
                        ),
                    ),
                })
            }
            _ => Err(ClientError::DaemonIncompatible {
                message: supervised_message(
                    path,
                    "the running daemon is incompatible with this mxr binary",
                ),
            }),
        }
    }

    /// Connect to `path` and read the daemon's build identity. A daemon older
    /// than `GetDaemonIdentity` stops reading the connection on it, so any
    /// failure there retries on a new connection with the full `GetStatus`.
    /// `None` means the daemon answered with something that is not an identity.
    pub async fn connect_with_identity(
        path: &Path,
        source: ClientKind,
    ) -> Result<(Self, Option<DaemonIdentity>), ClientError> {
        Self::connect(path, source)
            .await?
            .identify(path, source)
            .await
    }

    async fn identify(
        mut self,
        path: &Path,
        source: ClientKind,
    ) -> Result<(Self, Option<DaemonIdentity>), ClientError> {
        if let Ok(data) = self.request(Request::GetDaemonIdentity).await {
            return Ok((self, DaemonIdentity::from_response(data)));
        }
        let mut connection = Self::connect(path, source).await?;
        let data = connection.request(Request::GetStatus).await?;
        Ok((connection, DaemonIdentity::from_response(data)))
    }

    /// Connect through any [`Connector`], authenticate if required, and declare
    /// `source` before exposing the connection. Setup is bounded to five seconds;
    /// every later request retains this kind. The connection holds a
    /// [`BoxedIo`], so the same framing/correlation machinery serves whatever
    /// byte stream the connector produced.
    pub async fn connect_with(
        connector: &dyn Connector,
        source: ClientKind,
    ) -> Result<Self, ClientError> {
        Self::connect_with_timeout(connector, source, Duration::from_secs(5)).await
    }

    /// Connect with an explicit setup budget. Saved remote origins cross a
    /// proxy and a tailnet relay, so their callers pass a longer limit than the
    /// local default.
    pub async fn connect_with_timeout(
        connector: &dyn Connector,
        source: ClientKind,
        limit: Duration,
    ) -> Result<Self, ClientError> {
        let setup = async {
            let io = connector.connect().await?;
            let mut conn = Self {
                framed: Framed::new(io, IpcCodec::new()),
                next_id: AtomicU64::new(1),
                source,
                default_timeout: None,
                attachment_transfer_supported: None,
                system_mailbox_counts_unsupported: false,
                selected_remote: false,
                preview_attachment_declarations: std::collections::HashMap::new(),
                remote_workspace: None,
                remote_registration_identity: None,
                remote_capabilities: None,
                selection_generation: None,
                remote_admission: None,
                remote_shutdown_notice: None,
                declaration_pending: false,
                #[cfg(test)]
                standalone_dev_check: None,
                #[cfg(test)]
                selection_state_path: None,
                #[cfg(test)]
                selection_poll_interval: None,
            };
            if let Some(token) = connector.auth_token() {
                let response = conn
                    .setup_request(Request::Authenticate {
                        token: token.to_string(),
                    })
                    .await?;
                if !matches!(response, ResponseData::Authenticated) {
                    return Err(ClientError::DaemonIncompatible {
                        message: "daemon returned an unexpected authentication response".into(),
                    });
                }
            }
            let declaration = Request::DeclareClient {
                kind: source,
                protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
            };
            if connector.pipelines_declaration() {
                conn.framed.send(conn.envelope(0, declaration)).await?;
                conn.declaration_pending = true;
                return Ok(conn);
            }
            expect_declaration_ack(conn.setup_request(declaration).await?)?;
            Ok(conn)
        };
        tokio::time::timeout(limit, setup)
            .await
            .map_err(|_| ClientError::Timeout(limit))?
    }

    /// Read the acknowledgement of a pipelined client declaration. The daemon
    /// withholds events until it declares, so the ack is the first frame.
    async fn await_declaration(&mut self) -> Result<(), ClientError> {
        if !self.declaration_pending {
            return Ok(());
        }
        let response = match self.framed.next().await {
            Some(Ok(IpcMessage {
                id: 0,
                payload: IpcPayload::Response(response),
                ..
            })) => response,
            Some(Ok(frame)) => {
                return Err(ClientError::UnexpectedFrame {
                    frame_id: frame.id,
                    expected_id: 0,
                    is_response: matches!(frame.payload, IpcPayload::Response(_)),
                })
            }
            Some(Err(error)) => return Err(ClientError::Io(error)),
            None => return Err(ClientError::Closed),
        };
        self.declaration_pending = false;
        expect_declaration_ack(into_data(response)?)
    }

    /// Setup cannot consume or discard mailbox events: a peer releasing them
    /// before declaration is incompatible, even if it eventually replies.
    async fn setup_request(&mut self, request: Request) -> Result<ResponseData, ClientError> {
        let id = 0;
        self.framed.send(self.envelope(id, request)).await?;
        match self.framed.next().await {
            Some(Ok(IpcMessage {
                id: response_id,
                payload: IpcPayload::Response(response),
                ..
            })) if response_id == id => into_data(response),
            Some(Ok(frame)) => Err(ClientError::UnexpectedFrame {
                frame_id: frame.id,
                expected_id: id,
                is_response: matches!(frame.payload, IpcPayload::Response(_)),
            }),
            Some(Err(error)) => Err(ClientError::Io(error)),
            None => Err(ClientError::Closed),
        }
    }

    /// Set the timeout applied by [`Self::request`] (per-connection default).
    /// `None` — the default — means no timeout is applied by the connection
    /// itself.
    #[must_use]
    pub fn with_default_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.default_timeout = timeout;
        self
    }

    /// Seed the correlation-id counter. Connection-per-request callers that
    /// carry an externally-chosen request id (e.g. the web bridge's log/wire
    /// correlation id) use this so the id on the wire matches.
    #[must_use]
    pub fn with_start_id(mut self, start: u64) -> Self {
        self.next_id = AtomicU64::new(start);
        self
    }

    /// Forward every request through daemon-validated registration authority.
    /// Used by the same-origin hosted browser adapter over the local socket.
    pub fn with_remote_admission(
        mut self,
        client_id: String,
        secret: mxr_core::RemoteSecret,
    ) -> Self {
        self.selected_remote = true;
        self.remote_registration_identity = Some(("browser".into(), client_id.clone()));
        self.remote_admission = Some((client_id, secret));
        self
    }

    fn take_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn envelope(&self, id: u64, request: Request) -> IpcMessage {
        IpcMessage {
            expected_workspace: None,
            id,
            source: self.source,
            payload: IpcPayload::Request(request),
        }
    }

    /// Send `request` and return the daemon's correlated [`Response`] verbatim
    /// (both `Ok` and `Error` variants), forwarding any interleaved
    /// [`DaemonEvent`] frames to `on_event`. Applies `request_timeout` when
    /// `Some`.
    ///
    /// `on_event` runs synchronously between frame reads — keep it fast (write
    /// to a stream or push into a channel; never block).
    ///
    /// This is the low-level primitive: connection, timeout, and framing
    /// failures map to [`ClientError`], but a `Response::Error` from the daemon
    /// is returned as `Ok(Response::Error { .. })` so callers can inspect its
    /// full envelope. Use [`Self::request`] for the [`ResponseData`]-or-
    /// [`ClientError::Daemon`] shape.
    pub async fn request_response<F>(
        &mut self,
        request: Request,
        on_event: F,
        request_timeout: Option<Duration>,
    ) -> Result<Response, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        self.request_response_owned(request, None, on_event, request_timeout)
            .await
    }

    /// Ownership belongs to this command, never to mutable connection state.
    pub async fn request_response_owned<F>(
        &mut self,
        request: Request,
        expected_workspace: Option<&mxr_protocol::ArchiveWorkspaceData>,
        mut on_event: F,
        request_timeout: Option<Duration>,
    ) -> Result<Response, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        remote_connection::schedule_cleanup();
        if standalone_dev_client_enabled() {
            validate_standalone_dev_request(&request)?;
        }
        self.verify_selection().await?;
        if self.is_paired_remote() && matches!(request, Request::GetArchiveWorkspace) {
            let workspace = self.capture_workspace_with_events(&mut on_event).await?;
            return Ok(Response::Ok {
                data: ResponseData::ArchiveWorkspace { workspace },
            });
        }
        if self.selected_remote && selected_daemon::requires_local_account_setup(&request) {
            return Err(ClientError::Io(std::io::Error::other(
                "Account provisioning and credential/config maintenance are unsupported through a selected remote daemon; run account setup on the daemon host",
            )));
        }
        if request.requires_workspace_owner() && expected_workspace.is_none() {
            return Err(ClientError::Daemon {
                message: "This private command has no original workspace owner. Keep the work and explicitly reopen/review it before continuing.".into(),
                kind: IpcErrorKind::InvalidRequest,
                code: "workspace_owner_required".into(),
                retryable: false,
                details: None,
            });
        }
        if let Some(workspace) = expected_workspace {
            self.verify_workspace_with_events(workspace, &mut on_event)
                .await?;
        }
        let safety_preview =
            self.is_paired_remote() && matches!(request, Request::CheckDraftSafety { .. });
        let request = match self
            .prepare_draft_attachment_request(request, expected_workspace)
            .await
        {
            Ok(request) => request,
            Err(ClientError::Daemon {
                message,
                kind,
                code,
                retryable,
                details,
            }) => {
                return Ok(Response::Error {
                    message,
                    kind,
                    code,
                    retryable,
                    details,
                })
            }
            Err(error) => return Err(error),
        };
        if matches!(
            request,
            Request::PreviewDraftAttachment { .. }
                | Request::BeginDraftAttachment { .. }
                | Request::WriteDraftAttachmentChunk { .. }
                | Request::FinalizeDraftAttachment { .. }
        ) {
            self.require_draft_attachment_upload().await?;
        }
        if matches!(
            request,
            Request::RuleCategories { .. } | Request::ExplainCategoryMembership { .. }
        ) {
            let status = self
                .request_response_unchecked(
                    if self.is_paired_remote() {
                        Request::GetRemoteReady
                    } else {
                        Request::GetStatus
                    },
                    &mut on_event,
                    request_timeout,
                )
                .await?;
            match status {
                Response::Ok { data: ResponseData::RemoteReady { .. } } if matches!(request, Request::ExplainCategoryMembership { .. }) => {},
                Response::Ok { data: ResponseData::RemoteReady { .. } } => return Ok(Response::error_kinded("Executable category rules require local host administration", IpcErrorKind::Unsupported)),
                Response::Ok {data:ResponseData::Status {protocol_version,..}} if protocol_version >= mxr_protocol::IPC_PROTOCOL_VERSION => {},
                Response::Ok {data:ResponseData::Status {protocol_version,..}} => return Ok(Response::error_kinded(format!("Category rules require daemon IPC protocol {}; running daemon uses {protocol_version}. Update or restart the daemon before retrying.",mxr_protocol::IPC_PROTOCOL_VERSION),IpcErrorKind::Unsupported)),
                error @ Response::Error {..} => return Ok(error),
                _ => return Err(ClientError::Io(std::io::Error::other("Unexpected GetStatus response while checking category-rule support"))),
            }
        }
        if matches!(
            request,
            Request::GetAttachmentTransferMetadata { .. } | Request::ReadAttachmentChunk { .. }
        ) && self.attachment_transfer_supported != Some(true)
        {
            let status = self
                .request_response_unchecked(
                    if self.is_paired_remote() {
                        Request::GetRemoteReady
                    } else {
                        Request::GetStatus
                    },
                    &mut on_event,
                    request_timeout,
                )
                .await?;
            match status {
                error @ Response::Error { .. } => return Ok(error),
                Response::Ok {
                    data:
                        ResponseData::Status {
                            attachment_transfer_supported: true,
                            ..
                        }
                        | ResponseData::RemoteReady {
                            attachment_transfer_supported: true,
                            ..
                        },
                } => self.attachment_transfer_supported = Some(true),
                Response::Ok {
                    data:
                        ResponseData::Status {
                            attachment_transfer_supported: false,
                            ..
                        }
                        | ResponseData::RemoteReady {
                            attachment_transfer_supported: false,
                            ..
                        },
                } => {
                    return Ok(Response::error_kinded(
                        "Daemon does not support path-free attachment transfers; upgrade the daemon before downloading",
                        IpcErrorKind::Unsupported,
                    ));
                }
                _ => {
                    return Err(ClientError::Io(std::io::Error::other(
                        "Unexpected GetStatus response while checking attachment transfer support",
                    )));
                }
            }
        }
        if matches!(
            request,
            Request::GetArchiveWorkspace
                | Request::PreviewArchive { .. }
                | Request::SubmitArchive { .. }
                | Request::GetArchiveOperation { .. }
        ) {
            let status = self
                .request_response_unchecked(
                    if self.is_paired_remote() {
                        Request::GetRemoteReady
                    } else {
                        Request::GetStatus
                    },
                    &mut on_event,
                    request_timeout,
                )
                .await?;
            match status {
                error @ Response::Error { .. } => return Ok(error),
                Response::Ok {
                    data: ResponseData::RemoteReady { capabilities, .. },
                } if capabilities.contains(&mxr_core::RemoteCapability::MailTriage) => {}
                Response::Ok {
                    data: ResponseData::RemoteReady { .. },
                } => {
                    return Ok(Response::error_kinded(
                        "Recoverable Archive requires host-approved triage access",
                        IpcErrorKind::Unsupported,
                    ));
                }
                Response::Ok {
                    data:
                        ResponseData::Status {
                            archive_recovery_supported: true,
                            ..
                        },
                } => {}
                Response::Ok {
                    data:
                        ResponseData::Status {
                            archive_recovery_supported: false,
                            ..
                        },
                } => {
                    return Ok(Response::error_kinded(
                        "Daemon does not support recoverable Archive; upgrade before submitting",
                        IpcErrorKind::Unsupported,
                    ));
                }
                _ => {
                    return Err(ClientError::Io(std::io::Error::other(
                        "Unexpected GetStatus response while checking Archive support",
                    )));
                }
            }
        }
        if matches!(
            request,
            Request::SendDraft { .. }
                | Request::SendStoredDraft { .. }
                | Request::ScheduleSend { .. }
                | Request::GetSendOutcome { .. }
        ) {
            let status = self
                .request_response_unchecked(
                    if self.is_paired_remote() {
                        Request::GetRemoteReady
                    } else {
                        Request::GetStatus
                    },
                    &mut on_event,
                    request_timeout,
                )
                .await?;
            if !matches!(
                status,
                Response::Ok {
                    data: ResponseData::Status {
                        send_outcome_supported: true,
                        ..
                    } | ResponseData::RemoteReady {
                        send_outcome_supported: true,
                        ..
                    }
                }
            ) {
                return Ok(Response::error_kinded(
                    "Daemon does not support reviewed send outcomes; upgrade before sending",
                    mxr_protocol::IpcErrorKind::Unsupported,
                ));
            }
        }
        if matches!(
            request,
            Request::SaveDraft { .. }
                | Request::UpdateDraft { .. }
                | Request::DeleteDraft { .. }
                | Request::SaveDraftToServer { .. }
        ) {
            let status = self
                .request_response_unchecked(
                    if self.is_paired_remote() {
                        Request::GetRemoteReady
                    } else {
                        Request::GetStatus
                    },
                    &mut on_event,
                    request_timeout,
                )
                .await?;
            if !matches!(
                status,
                Response::Ok {
                    data: ResponseData::Status {
                        draft_revision_supported: true,
                        send_outcome_supported: true,
                        ..
                    } | ResponseData::RemoteReady {
                        draft_revision_supported: true,
                        send_outcome_supported: true,
                        ..
                    }
                }
            ) {
                return Ok(Response::error_kinded("Daemon does not support durable draft revisions; upgrade the daemon before saving or deleting drafts", mxr_protocol::IpcErrorKind::Unsupported));
            }
        }
        let recovery = selection_recovery::identity(
            &request,
            expected_workspace.or(self.remote_workspace.as_ref()),
        );
        let response = self
            .request_response_unchecked_owned_with_recovery(
                request,
                on_event,
                request_timeout,
                expected_workspace,
                Some(&recovery),
            )
            .await?;
        if let Err(error) = self.verify_standalone_dev_profile() {
            let _ = tokio::time::timeout(Duration::from_secs(1), self.framed.close()).await;
            return Err(match error {
                ClientError::DaemonIncompatible { message } => {
                    selection_recovery::standalone_dev_revoked(recovery, Some(&response), message)
                }
                other => other,
            });
        }
        if self.selection_generation.is_some()
            && !matches!(
                check_selection_generation(self.selection_generation_check()).await,
                Ok(true)
            )
        {
            let _ = tokio::time::timeout(Duration::from_secs(1), self.framed.close()).await;
        }
        if safety_preview {
            if let Response::Ok {
                data: ResponseData::DraftPreview { report, .. },
            } = response
            {
                return Ok(Response::Ok {
                    data: ResponseData::DraftSafetyReportResponse { report },
                });
            }
        }
        Ok(response)
    }

    async fn request_response_unchecked<F>(
        &mut self,
        request: Request,
        on_event: F,
        request_timeout: Option<Duration>,
    ) -> Result<Response, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        self.request_response_unchecked_owned_with_recovery(
            request,
            on_event,
            request_timeout,
            None,
            None,
        )
        .await
    }

    async fn request_response_unchecked_owned<F>(
        &mut self,
        request: Request,
        on_event: F,
        request_timeout: Option<Duration>,
        expected_workspace: Option<&mxr_protocol::ArchiveWorkspaceData>,
    ) -> Result<Response, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        self.request_response_unchecked_owned_with_recovery(
            request,
            on_event,
            request_timeout,
            expected_workspace,
            None,
        )
        .await
    }

    async fn request_response_unchecked_owned_with_recovery<F>(
        &mut self,
        request: Request,
        mut on_event: F,
        request_timeout: Option<Duration>,
        expected_workspace: Option<&mxr_protocol::ArchiveWorkspaceData>,
        recovery: Option<&serde_json::Value>,
    ) -> Result<Response, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        let id = self.take_id();
        let request = match &self.remote_admission {
            Some((client_id, mail_secret)) => Request::RemoteRead {
                expected_workspace: expected_workspace.cloned(),
                client_id: client_id.clone(),
                mail_secret: mail_secret.clone(),
                request: Box::new(request),
            },
            None => request,
        };
        if let Err(error) = self.verify_standalone_dev_profile() {
            let _ = tokio::time::timeout(Duration::from_secs(1), self.framed.close()).await;
            return Err(error);
        }
        let mut message = self.envelope(id, request);
        message.expected_workspace = expected_workspace.cloned();
        self.framed.send(message).await?;

        let selection_poll_interval = {
            #[cfg(test)]
            {
                self.selection_poll_interval
                    .unwrap_or(Duration::from_millis(200))
            }
            #[cfg(not(test))]
            {
                Duration::from_millis(200)
            }
        };
        let selection_watched = self.selection_generation.is_some();
        let selection_error = |recovery: Option<&serde_json::Value>| match recovery {
            Some(recovery) => selection_recovery::interrupted(recovery.clone(), None),
            None => ClientError::Io(std::io::Error::other(
                selected_daemon::SELECTION_CHANGED_MESSAGE,
            )),
        };

        let wait_for_response = async {
            self.await_declaration().await?;
            loop {
                let next_frame = if selection_watched {
                    tokio::select! {
                        biased;
                        frame = self.framed.next() => Some(frame),
                        _ = tokio::time::sleep(selection_poll_interval) => None,
                    }
                } else {
                    Some(self.framed.next().await)
                };
                match next_frame {
                    None => {
                        if !matches!(
                            check_selection_generation(self.selection_generation_check()).await,
                            Ok(true)
                        ) {
                            let _ =
                                tokio::time::timeout(Duration::from_secs(1), self.framed.close())
                                    .await;
                            return Err(selection_error(recovery));
                        }
                    }
                    Some(Some(Ok(frame))) => match frame.payload {
                        IpcPayload::Response(response) if frame.id == id => return Ok(response),
                        IpcPayload::Event(event) => {
                            if let Err(error) = self.verify_standalone_dev_profile() {
                                let _ = tokio::time::timeout(
                                    Duration::from_secs(1),
                                    self.framed.close(),
                                )
                                .await;
                                return Err(match (recovery, error) {
                                    (
                                        Some(recovery),
                                        ClientError::DaemonIncompatible { message },
                                    ) => selection_recovery::standalone_dev_revoked(
                                        recovery.clone(),
                                        None,
                                        message,
                                    ),
                                    (_, error) => error,
                                });
                            }
                            if selection_watched
                                && !matches!(
                                    check_selection_generation(self.selection_generation_check())
                                        .await,
                                    Ok(true)
                                )
                            {
                                let _ = tokio::time::timeout(
                                    Duration::from_secs(1),
                                    self.framed.close(),
                                )
                                .await;
                                return Err(selection_error(recovery));
                            }
                            on_event(event);
                        }
                        IpcPayload::Response(_) => {
                            return Err(ClientError::UnexpectedFrame {
                                frame_id: frame.id,
                                expected_id: id,
                                is_response: true,
                            })
                        }
                        _ => {
                            return Err(ClientError::UnexpectedFrame {
                                frame_id: frame.id,
                                expected_id: id,
                                is_response: false,
                            })
                        }
                    },
                    Some(Some(Err(error))) => {
                        if selection_watched
                            && !matches!(
                                check_selection_generation(self.selection_generation_check()).await,
                                Ok(true)
                            )
                        {
                            let _ =
                                tokio::time::timeout(Duration::from_secs(1), self.framed.close())
                                    .await;
                            return Err(selection_error(recovery));
                        }
                        return Err(ClientError::Io(error));
                    }
                    Some(None) => {
                        if selection_watched
                            && !matches!(
                                check_selection_generation(self.selection_generation_check()).await,
                                Ok(true)
                            )
                        {
                            return Err(selection_error(recovery));
                        }
                        return Err(ClientError::Closed);
                    }
                }
            }
        };

        let result = match request_timeout {
            Some(duration) => match tokio::time::timeout(duration, wait_for_response).await {
                Ok(result) => result,
                Err(_) => Err(ClientError::Timeout(duration)),
            },
            None => wait_for_response.await,
        };
        if matches!(result, Err(ClientError::Timeout(_)))
            && selection_watched
            && !matches!(
                check_selection_generation(self.selection_generation_check()).await,
                Ok(true)
            )
        {
            let _ = tokio::time::timeout(Duration::from_secs(1), self.framed.close()).await;
            return Err(selection_error(recovery));
        }
        result
    }

    pub async fn capture_workspace(
        &mut self,
    ) -> Result<mxr_protocol::ArchiveWorkspaceData, ClientError> {
        self.capture_workspace_with_events(drop_event).await
    }

    pub async fn capture_workspace_with_events<F>(
        &mut self,
        mut on_event: F,
    ) -> Result<mxr_protocol::ArchiveWorkspaceData, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        self.verify_selection().await?;
        if self.is_paired_remote() {
            match self
                .request_response_unchecked(
                    Request::GetRemoteReady,
                    &mut on_event,
                    self.default_timeout,
                )
                .await?
            {
                Response::Ok {
                    data:
                        ResponseData::RemoteReady {
                            workspace,
                            protocol_version,
                            min_protocol_version,
                            capabilities,
                            ..
                        },
                } if self
                    .remote_workspace
                    .as_ref()
                    .is_none_or(|expected| expected == &workspace)
                    && mxr_protocol::is_ipc_protocol_compatible(
                        mxr_protocol::IPC_PROTOCOL_VERSION,
                        mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                        protocol_version,
                        min_protocol_version.unwrap_or(protocol_version),
                    ) =>
                {
                    self.remote_workspace = Some(workspace.clone());
                    self.remote_capabilities = Some(capabilities);
                    return Ok(workspace);
                }
                _ => {
                    return Err(workspace_error(
                        "workspace_conflict",
                        "Remote workspace identity changed; reopen the original workspace",
                    ))
                }
            }
        }
        match self.request_response_unchecked(Request::GetStatus, &mut on_event, self.default_timeout).await? {
            Response::Ok { data: ResponseData::Status { workspace_owner_supported: true, .. } } => (),
            _ => return Err(workspace_error("workspace_owner_unsupported", "Daemon does not support workspace ownership; upgrade before replaying private work")),
        }
        match self
            .request_response_unchecked(
                Request::GetArchiveWorkspace,
                &mut on_event,
                self.default_timeout,
            )
            .await?
        {
            Response::Ok {
                data: ResponseData::ArchiveWorkspace { workspace },
            } => Ok(workspace),
            response => into_data(response).and_then(|_| {
                Err(workspace_error(
                    "workspace_owner_unavailable",
                    "Cannot obtain selected workspace identity",
                ))
            }),
        }
    }

    pub async fn verify_workspace(
        &mut self,
        expected: &mxr_protocol::ArchiveWorkspaceData,
    ) -> Result<(), ClientError> {
        self.verify_workspace_with_events(expected, drop_event)
            .await
    }

    async fn verify_workspace_with_events<F>(
        &mut self,
        expected: &mxr_protocol::ArchiveWorkspaceData,
        on_event: F,
    ) -> Result<(), ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        if self.capture_workspace_with_events(on_event).await? != *expected {
            return Err(workspace_error("workspace_conflict", "Selected workspace or recovery generation changed; return to the original workspace to recover retained private work"));
        }
        Ok(())
    }

    pub async fn request_owned(
        &mut self,
        request: Request,
        workspace: &mxr_protocol::ArchiveWorkspaceData,
    ) -> Result<ResponseData, ClientError> {
        into_data(
            self.request_response_owned(request, Some(workspace), drop_event, self.default_timeout)
                .await?,
        )
    }

    /// Limit this connection to strict local reads. The daemon enforces the
    /// limit for the rest of the connection; nothing lifts it.
    pub async fn restrict_to_local_reads(&mut self) -> Result<(), ClientError> {
        match self.request(Request::RestrictToLocalReads).await? {
            ResponseData::Ack => Ok(()),
            _ => Err(ClientError::DaemonIncompatible {
                message:
                    "daemon did not accept the local-read limit; update host and clients together"
                        .into(),
            }),
        }
    }

    /// Send `request` and return its [`ResponseData`] payload, mapping a
    /// `Response::Error` to [`ClientError::Daemon`]. Applies the connection's
    /// [default timeout](Self::with_default_timeout).
    pub async fn request(&mut self, request: Request) -> Result<ResponseData, ClientError> {
        let request_timeout = self.default_timeout;
        into_data(
            self.request_response(request, drop_event, request_timeout)
                .await?,
        )
    }

    /// Like [`Self::request`], but forwards interleaved [`DaemonEvent`] frames
    /// to `on_event` — the long-running-operation progress pattern (sync,
    /// reindex, rebuild). No timeout is applied.
    pub async fn request_with_events<F>(
        &mut self,
        request: Request,
        on_event: F,
    ) -> Result<ResponseData, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        into_data(self.request_response(request, on_event, None).await?)
    }

    pub(crate) async fn request_with_events_default_timeout<F>(
        &mut self,
        request: Request,
        on_event: F,
    ) -> Result<ResponseData, ClientError>
    where
        F: FnMut(DaemonEvent),
    {
        let request_timeout = self.default_timeout;
        into_data(
            self.request_response(request, on_event, request_timeout)
                .await?,
        )
    }

    /// Fire-and-forget: send `request` without awaiting a response.
    pub async fn notify(&mut self, request: Request) -> Result<(), ClientError> {
        if standalone_dev_client_enabled() {
            validate_standalone_dev_request(&request)?;
        }
        self.verify_selection().await?;
        if self.remote_admission.is_some() {
            return self.request(request).await.map(|_| ());
        }
        if matches!(
            request,
            Request::PreviewArchive { .. }
                | Request::SubmitArchive { .. }
                | Request::SaveDraft { .. }
                | Request::UpdateDraft { .. }
                | Request::DeleteDraft { .. }
                | Request::SaveDraftToServer { .. }
        ) {
            return self.request(request).await.map(|_| ());
        }
        let id = self.take_id();
        let message = self.envelope(id, request);
        self.framed.send(message).await?;
        Ok(())
    }

    /// Read the next frame from the connection (a [`Response`] or an
    /// unsolicited [`DaemonEvent`], surfaced as the raw [`IpcMessage`]).
    ///
    /// Cancel-safe: dropping the returned future leaves any partially-read
    /// frame buffered inside the connection, so it is safe to use as a
    /// `tokio::select!` branch.
    pub async fn next_event(&mut self) -> Result<IpcMessage, ClientError> {
        self.verify_selection().await?;
        if let Some(event) = self.remote_shutdown_notice.take() {
            return Ok(IpcMessage {
                expected_workspace: None,
                id: 0,
                source: ClientKind::Daemon,
                payload: IpcPayload::Event(event),
            });
        }
        self.await_declaration().await?;
        loop {
            self.verify_selection().await?;
            remote_connection::schedule_cleanup();
            tokio::select! {
                message = self.framed.next() => {
                    if let Err(error) = self.verify_standalone_dev_profile() {
                        let _ = tokio::time::timeout(Duration::from_secs(1), self.framed.close()).await;
                        return Err(error);
                    }
                    return match message {
                        Some(Ok(message)) => Ok(message),
                        Some(Err(error)) => Err(ClientError::Io(error)),
                        None => Err(ClientError::Closed),
                    };
                }
                _ = tokio::time::sleep(Duration::from_secs(1)), if self.selection_generation.is_some() || standalone_dev_client_enabled() => (),
            }
        }
    }
    fn verify_standalone_dev_profile(&self) -> Result<(), ClientError> {
        #[cfg(test)]
        if let Some(check) = &self.standalone_dev_check {
            return check();
        }
        if standalone_dev_client_enabled() {
            let identity_path = crate::daemon_process::daemon_identity_file_path();
            let record = crate::daemon_process::read_daemon_identity_file();
            validate_standalone_dev_profile_record(record.as_ref(), &identity_path)?;
        }
        Ok(())
    }
    fn selection_generation_check(&self) -> Option<(u64, PathBuf)> {
        let generation = self.selection_generation?;
        #[cfg(test)]
        let path = self
            .selection_state_path
            .clone()
            .unwrap_or_else(mxr_config::connection_state::path);
        #[cfg(not(test))]
        let path = mxr_config::connection_state::path();
        Some((generation, path))
    }

    async fn verify_selection(&mut self) -> Result<(), ClientError> {
        if let Err(error) = self.verify_standalone_dev_profile() {
            let _ = tokio::time::timeout(Duration::from_secs(1), self.framed.close()).await;
            return Err(error);
        }
        if !check_selection_generation(self.selection_generation_check()).await? {
            let _ = tokio::time::timeout(Duration::from_secs(1), self.framed.close()).await;
            return Err(ClientError::Io(std::io::Error::other(
                selected_daemon::SELECTION_CHANGED_MESSAGE,
            )));
        }
        Ok(())
    }
}

async fn check_selection_generation(check: Option<(u64, PathBuf)>) -> Result<bool, ClientError> {
    let Some((generation, path)) = check else {
        return Ok(true);
    };
    let state = tokio::task::spawn_blocking(move || mxr_config::connection_state::read(&path))
        .await
        .map_err(|_| ClientError::Closed)??;
    Ok(state.generation == generation)
}

fn supervised_connection_error(path: &Path, reason: &str) -> ClientError {
    ClientError::Io(std::io::Error::other(supervised_message(path, reason)))
}

fn supervised_message(path: &Path, reason: &str) -> String {
    format!(
        "{} ({}): {reason}",
        daemon_autostart_disabled_message(),
        path.display()
    )
}

fn drop_event(_event: DaemonEvent) {}

fn expect_declaration_ack(response: ResponseData) -> Result<(), ClientError> {
    if matches!(response, ResponseData::Ack) {
        return Ok(());
    }
    Err(ClientError::DaemonIncompatible {
        message:
            "daemon did not acknowledge the client declaration; update host and clients together"
                .into(),
    })
}

fn into_data(response: Response) -> Result<ResponseData, ClientError> {
    match response {
        Response::Ok { data } => Ok(data),
        Response::Error {
            message,
            kind,
            retryable,
            code,
            details,
        } => Err(ClientError::Daemon {
            message,
            kind,
            retryable,
            code,
            details,
        }),
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::panic,
        reason = "tests assert directly on fixtures"
    )]

    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use tokio::net::UnixListener;

    /// Accept only the setup frame; ordinary responses remain controlled by
    /// each fixture so protocol behavior under test cannot be hidden here.
    pub(crate) async fn accept_declaration<S>(framed: &mut Framed<S, IpcCodec>)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let frame = framed.next().await.unwrap().unwrap();
        let IpcPayload::Request(Request::DeclareClient {
            kind,
            protocol_version,
        }) = frame.payload
        else {
            panic!("expected client declaration, got {frame:?}");
        };
        assert_eq!(kind, frame.source);
        assert_eq!(protocol_version, mxr_protocol::IPC_PROTOCOL_VERSION);
        framed
            .send(IpcMessage {
                expected_workspace: None,
                id: frame.id,
                source: ClientKind::Daemon,
                payload: IpcPayload::Response(Response::Ok {
                    data: ResponseData::Ack,
                }),
            })
            .await
            .unwrap();
    }

    /// A minimal daemon stand-in that speaks the real [`IpcCodec`] over a Unix
    /// socket. `responder` maps a decoded [`Request`] to an optional
    /// [`Response`] (return `None` to stay silent — e.g. to exercise the
    /// timeout path); `preamble` frames are pushed to every accepted
    /// connection before any request is read (used for event-stream tests).
    async fn spawn_fake_daemon<F>(
        socket_path: &Path,
        preamble: Vec<IpcMessage>,
        responder: F,
    ) -> tokio::task::JoinHandle<()>
    where
        F: Fn(&IpcMessage) -> Option<Response> + Send + Sync + 'static,
    {
        let responder = Arc::new(responder);
        let listener = UnixListener::bind(socket_path).unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let responder = responder.clone();
                let preamble = preamble.clone();
                tokio::spawn(async move {
                    let mut framed = Framed::new(stream, IpcCodec::new());
                    accept_declaration(&mut framed).await;
                    for frame in preamble {
                        if framed.send(frame).await.is_err() {
                            return;
                        }
                    }
                    while let Some(Ok(message)) = framed.next().await {
                        if let Some(response) = responder(&message) {
                            let reply = IpcMessage {
                                expected_workspace: None,
                                id: message.id,
                                source: ClientKind::Daemon,
                                payload: IpcPayload::Response(response),
                            };
                            if framed.send(reply).await.is_err() {
                                return;
                            }
                        }
                    }
                });
            }
        })
    }

    fn status_response(
        protocol_version: u32,
        daemon_version: Option<&str>,
        daemon_build_id: Option<String>,
    ) -> Response {
        Response::Ok {
            data: serde_json::from_value(serde_json::json!({
                "kind": "Status",
                "uptime_secs": 0,
                "accounts": [],
                "total_messages": 0,
                "protocol_version": protocol_version,
                "daemon_version": daemon_version,
                "daemon_build_id": daemon_build_id,
            }))
            .expect("status fixture should deserialize"),
        }
    }

    fn event_frame(event: DaemonEvent) -> IpcMessage {
        IpcMessage {
            expected_workspace: None,
            id: 0,
            source: ClientKind::Daemon,
            payload: IpcPayload::Event(event),
        }
    }

    fn sync_completed() -> DaemonEvent {
        DaemonEvent::SyncCompleted {
            account_id: mxr_core::id::AccountId::new(),
            messages_synced: 3,
        }
    }

    #[tokio::test]
    async fn browser_admission_wraps_requests_notifications_and_original_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let workspace = mxr_protocol::ArchiveWorkspaceData {
            workspace_id: "original".into(),
            recovery_generation: "epoch".into(),
        };
        let expected = workspace.clone();
        let server = spawn_fake_daemon(&sock, Vec::new(), move |message| {
            let IpcPayload::Request(Request::RemoteRead {
                expected_workspace,
                client_id,
                mail_secret,
                request,
            }) = &message.payload
            else {
                panic!("unscoped browser request");
            };
            assert_eq!(client_id, "browser:fixture");
            assert_eq!(mail_secret.expose(), "a".repeat(64));
            assert!(matches!(**request, Request::Ping));
            if let Some(owner) = expected_workspace {
                assert_eq!(owner, &expected);
            }
            Some(Response::Ok {
                data: ResponseData::Pong,
            })
        })
        .await;
        let mut connection = IpcConnection::connect(&sock, ClientKind::Web)
            .await
            .unwrap()
            .with_remote_admission(
                "browser:fixture".into(),
                mxr_core::RemoteSecret::new("a".repeat(64)),
            );
        assert!(matches!(
            connection.request(Request::Ping).await.unwrap(),
            ResponseData::Pong
        ));
        connection.notify(Request::Ping).await.unwrap();
        connection
            .request_response_unchecked_owned(Request::Ping, |_| {}, None, Some(&workspace))
            .await
            .unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn browser_captures_remote_owner_and_refuses_a_changed_owner_before_private_work() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let calls = Arc::new(AtomicU64::new(0));
        let seen = calls.clone();
        let server = spawn_fake_daemon(&sock, Vec::new(), move |message| {
            let IpcPayload::Request(Request::RemoteRead { request, .. }) = &message.payload else {
                panic!("browser request lost its authority");
            };
            assert!(
                matches!(**request, Request::GetRemoteReady),
                "private work reached a changed owner"
            );
            let generation = if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                "original"
            } else {
                "restored"
            };
            Some(Response::Ok {
                data: ResponseData::RemoteReady {
                    accepting_mail: true,
                    shutdown_deadline_at: None,
                    boot_id: "boot".into(),
                    attachment_transfer_supported: true,
                    capabilities: vec![mxr_core::RemoteCapability::MailRead],
                    draft_attachment_upload_supported: true,
                    draft_revision_supported: true,
                    send_outcome_supported: true,
                    protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
                    min_protocol_version: Some(mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION),
                    host_id: "host".into(),
                    client_id: "browser:fixture".into(),
                    workspace: mxr_protocol::ArchiveWorkspaceData {
                        workspace_id: "mailbox".into(),
                        recovery_generation: generation.into(),
                    },
                },
            })
        })
        .await;
        let mut connection = IpcConnection::connect(&sock, ClientKind::Web)
            .await
            .unwrap()
            .with_remote_admission(
                "browser:fixture".into(),
                mxr_core::RemoteSecret::new("a".repeat(64)),
            );
        let original = connection.capture_workspace().await.unwrap();
        assert_eq!(original.recovery_generation, "original");
        let error = connection
            .request_owned(Request::Ping, &original)
            .await
            .unwrap_err();
        assert!(
            matches!(error, ClientError::Daemon { ref code, .. } if code == "workspace_conflict")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        server.abort();
    }

    #[tokio::test]
    async fn request_correlates_response_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let _server = spawn_fake_daemon(&sock, Vec::new(), |message| match &message.payload {
            IpcPayload::Request(Request::Ping) => Some(Response::Ok {
                data: ResponseData::Pong,
            }),
            _ => None,
        })
        .await;

        let mut conn = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .unwrap();
        assert!(matches!(
            conn.request(Request::Ping).await.unwrap(),
            ResponseData::Pong
        ));
        assert!(matches!(
            conn.request(Request::Ping).await.unwrap(),
            ResponseData::Pong
        ));
    }

    /// A daemon that predates the request closes the connection when it
    /// cannot decode it. The helper reconnects before returning, remembers the
    /// daemon does not support it, and the caller's next request works.
    #[tokio::test]
    async fn system_mailbox_counts_survive_a_daemon_that_closes_on_the_unknown_request() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let listener = tokio::net::UnixListener::bind(&sock).unwrap();
        let counts_seen = Arc::new(std::sync::Mutex::new(0usize));
        let connections = Arc::new(std::sync::Mutex::new(0usize));
        let (counts_writer, connections_writer) = (counts_seen.clone(), connections.clone());
        let _server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                *connections_writer.lock().unwrap() += 1;
                let counts_writer = counts_writer.clone();
                tokio::spawn(async move {
                    let mut framed = Framed::new(stream, IpcCodec::new());
                    accept_declaration(&mut framed).await;
                    while let Some(Ok(message)) = framed.next().await {
                        let IpcPayload::Request(request) = message.payload else {
                            continue;
                        };
                        let response = match request {
                            Request::SystemMailboxCounts { .. } => {
                                *counts_writer.lock().unwrap() += 1;
                                return;
                            }
                            Request::Ping => Response::Ok {
                                data: ResponseData::Pong,
                            },
                            _ => continue,
                        };
                        framed
                            .send(IpcMessage {
                                id: message.id,
                                expected_workspace: None,
                                source: ClientKind::Daemon,
                                payload: IpcPayload::Response(response),
                            })
                            .await
                            .unwrap();
                    }
                });
            }
        });

        let mut conn = IpcConnection::connect(&sock, ClientKind::Tui)
            .await
            .unwrap();
        let path = sock.clone();
        let counts = conn
            .system_mailbox_counts(None, || async move {
                IpcConnection::connect(&path, ClientKind::Tui).await
            })
            .await
            .unwrap();
        assert_eq!(counts, None, "unsupported means use the label counts");
        assert!(matches!(
            conn.request(Request::Ping).await.unwrap(),
            ResponseData::Pong
        ));
        let path = sock.clone();
        assert_eq!(
            conn.system_mailbox_counts(None, || async move {
                IpcConnection::connect(&path, ClientKind::Tui).await
            })
            .await
            .unwrap(),
            None
        );
        assert_eq!(*counts_seen.lock().unwrap(), 1, "asked the old daemon once");
        assert_eq!(*connections.lock().unwrap(), 2, "reconnected exactly once");
        assert!(matches!(
            conn.request(Request::Ping).await.unwrap(),
            ResponseData::Pong
        ));
    }

    #[tokio::test]
    async fn supervised_connection_rejects_mismatched_protocol_version_or_build() {
        let mismatches = [
            (
                mxr_protocol::IPC_PROTOCOL_VERSION - 1,
                Some(env!("CARGO_PKG_VERSION")),
                Some(current_daemon_build_id()),
            ),
            (
                mxr_protocol::IPC_PROTOCOL_VERSION + 1,
                Some(env!("CARGO_PKG_VERSION")),
                Some(current_daemon_build_id()),
            ),
            (
                mxr_protocol::IPC_PROTOCOL_VERSION,
                Some("0.0.0"),
                Some(current_daemon_build_id()),
            ),
            (
                mxr_protocol::IPC_PROTOCOL_VERSION,
                Some(env!("CARGO_PKG_VERSION")),
                Some("other-build".to_string()),
            ),
        ];

        for (index, (protocol, version, build_id)) in mismatches.into_iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let sock = dir.path().join(format!("mxr-{index}.sock"));
            let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen_writer = seen.clone();
            let _server =
                spawn_fake_daemon(&sock, Vec::new(), move |message| match &message.payload {
                    IpcPayload::Request(Request::GetDaemonIdentity) => {
                        seen_writer.lock().unwrap().push("identity");
                        Some(Response::Ok {
                            data: ResponseData::DaemonIdentity {
                                protocol_version: protocol,
                                daemon_version: version.unwrap_or_default().into(),
                                daemon_build_id: build_id.clone().unwrap_or_default(),
                                daemon_pid: 1,
                            },
                        })
                    }
                    IpcPayload::Request(Request::GetStatus) => {
                        seen_writer.lock().unwrap().push("status");
                        Some(status_response(protocol, version, build_id.clone()))
                    }
                    IpcPayload::Request(Request::Ping) => {
                        seen_writer.lock().unwrap().push("ping");
                        Some(Response::Ok {
                            data: ResponseData::Pong,
                        })
                    }
                    _ => None,
                })
                .await;

            let error = match IpcConnection::connect_supervised(&sock, ClientKind::Tui).await {
                Ok(_) => panic!("mismatched supervised daemon identity was accepted"),
                Err(error) => error,
            };
            assert!(error.to_string().contains("incompatible"), "{error}");
            if protocol != mxr_protocol::IPC_PROTOCOL_VERSION {
                let message = error.to_string();
                assert!(
                    message.contains(&format!(
                        "requires IPC protocol {}",
                        mxr_protocol::IPC_PROTOCOL_VERSION
                    )),
                    "{message}"
                );
                assert!(
                    message.contains(&format!("local daemon uses {protocol}")),
                    "{message}"
                );
                assert!(message.contains("service manager"), "{message}");
            }
            assert_eq!(seen.lock().unwrap().as_slice(), &["identity"]);
        }
    }

    #[tokio::test]
    async fn unexpected_response_id_is_a_typed_error() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let server = tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await {
                let mut framed = Framed::new(stream, IpcCodec::new());
                accept_declaration(&mut framed).await;
                if let Some(Ok(message)) = framed.next().await {
                    let _ = framed
                        .send(IpcMessage {
                            expected_workspace: None,
                            id: message.id.wrapping_add(100),
                            source: ClientKind::Daemon,
                            payload: IpcPayload::Response(Response::Ok {
                                data: ResponseData::Pong,
                            }),
                        })
                        .await;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });

        let mut conn = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .unwrap();
        match conn.request(Request::Ping).await {
            Err(ClientError::UnexpectedFrame {
                is_response,
                expected_id,
                frame_id,
            }) => {
                assert!(is_response);
                assert_eq!(expected_id, 1);
                assert_eq!(frame_id, 101);
            }
            other => panic!("expected UnexpectedFrame, got {other:?}"),
        }
        server.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn request_times_out_when_daemon_never_replies() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let _server = spawn_fake_daemon(&sock, Vec::new(), |_| None).await;

        let mut conn = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .unwrap()
            .with_default_timeout(Some(Duration::from_secs(120)));
        let error = conn.request(Request::Ping).await.unwrap_err();
        assert!(
            matches!(error, ClientError::Timeout(d) if d == Duration::from_secs(120)),
            "unexpected error: {error:?}"
        );
    }

    #[tokio::test]
    async fn daemon_error_maps_to_kinded_client_error() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let _server = spawn_fake_daemon(&sock, Vec::new(), |_| {
            Some(Response::error_kinded(
                "mailbox not found",
                IpcErrorKind::NotFound,
            ))
        })
        .await;

        let mut conn = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .unwrap();
        let error = conn.request(Request::Ping).await.unwrap_err();
        match error {
            ClientError::Daemon {
                message,
                kind,
                retryable,
                ..
            } => {
                assert_eq!(message, "mailbox not found");
                assert_eq!(kind, IpcErrorKind::NotFound);
                assert!(!retryable);
            }
            other => panic!("expected Daemon error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn remote_preflights_return_unsupported_without_dispatching_the_operation() {
        for request in [
            Request::RuleCategories {
                form: mxr_protocol::RuleFormData {
                    account_id: None,
                    id: None,
                    name: "Fixture category".into(),
                    condition: "all".into(),
                    action: "archive".into(),
                    priority: 0,
                    enabled: true,
                },
                preview_token: None,
                delete: false,
            },
            Request::GetArchiveOperation {
                identity: mxr_protocol::ArchiveIdentityData {
                    operation_id: "fixture-operation".into(),
                    caller_id: "fixture-caller".into(),
                    workspace: mxr_protocol::ArchiveWorkspaceData {
                        workspace_id: "fixture-workspace".into(),
                        recovery_generation: "fixture-generation".into(),
                    },
                },
            },
            Request::GetAttachmentTransferMetadata {
                message_id: mxr_core::MessageId::new(),
                attachment_id: mxr_core::AttachmentId::new(),
            },
        ] {
            let dir = tempfile::tempdir().unwrap();
            let sock = dir.path().join("mxr.sock");
            let calls = Arc::new(AtomicU64::new(0));
            let server_calls = calls.clone();
            let server = spawn_fake_daemon(&sock, Vec::new(), move |message| {
                assert!(matches!(
                    message.payload,
                    IpcPayload::Request(Request::GetRemoteReady)
                ));
                server_calls.fetch_add(1, Ordering::SeqCst);
                Some(Response::Ok {
                    data: ResponseData::RemoteReady {
                        boot_id: "fixture-boot".into(),
                        accepting_mail: true,
                        shutdown_deadline_at: None,
                        attachment_transfer_supported: false,
                        capabilities: vec![mxr_core::RemoteCapability::MailRead],
                        draft_attachment_upload_supported: false,
                        draft_revision_supported: false,
                        send_outcome_supported: false,
                        protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
                        min_protocol_version: Some(
                            mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                        ),
                        host_id: "fixture-host".into(),
                        client_id: "fixture-client".into(),
                        workspace: mxr_protocol::ArchiveWorkspaceData {
                            workspace_id: "fixture-workspace".into(),
                            recovery_generation: "fixture-generation".into(),
                        },
                    },
                })
            })
            .await;
            let mut connection = IpcConnection::connect(&sock, ClientKind::Cli)
                .await
                .unwrap();
            connection.selected_remote = true;
            connection.remote_registration_identity =
                Some(("fixture-host".into(), "fixture-client".into()));
            let response = connection
                .request_response(request, |_| {}, None)
                .await
                .unwrap();
            assert!(matches!(
                response,
                Response::Error {
                    kind: IpcErrorKind::Unsupported,
                    ..
                }
            ));
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            server.abort();
        }
    }

    #[tokio::test]
    async fn events_interleaved_before_response_are_forwarded_then_response_returned() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let _server = spawn_fake_daemon(
            &sock,
            vec![event_frame(sync_completed()), event_frame(sync_completed())],
            |message| match &message.payload {
                IpcPayload::Request(Request::Ping) => Some(Response::Ok {
                    data: ResponseData::Pong,
                }),
                _ => None,
            },
        )
        .await;

        let mut conn = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .unwrap();
        let count = Arc::new(AtomicU64::new(0));
        let sink = count.clone();
        let data = conn
            .request_with_events(Request::Ping, move |_event| {
                sink.fetch_add(1, Ordering::Relaxed);
            })
            .await
            .unwrap();
        assert!(matches!(data, ResponseData::Pong));
        assert_eq!(count.load(Ordering::Relaxed), 2, "both events forwarded");
    }

    #[tokio::test]
    async fn in_flight_event_revocation_retains_recovery_identity_and_suppresses_event() {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let _server =
            spawn_fake_daemon(
                &sock,
                vec![event_frame(sync_completed())],
                |message| match &message.payload {
                    IpcPayload::Request(Request::GetJob { .. }) => Some(Response::Ok {
                        data: ResponseData::Ack,
                    }),
                    _ => None,
                },
            )
            .await;

        let mut conn = IpcConnection::connect(&sock, ClientKind::Tui)
            .await
            .unwrap();
        let checks = Arc::new(AtomicU64::new(0));
        let checks_ref = checks.clone();
        conn.standalone_dev_check = Some(Box::new(move || {
            if checks_ref.fetch_add(1, Ordering::SeqCst) < 2 {
                Ok(())
            } else {
                Err(ClientError::DaemonIncompatible {
                    message: "refusing to start standalone dev client: daemon identity is not marked fake-only"
                        .into(),
                })
            }
        }));
        let forwarded = Arc::new(AtomicU64::new(0));
        let sink = forwarded.clone();
        let error = conn
            .request_with_events(
                Request::GetJob {
                    job_id: "job-in-flight".into(),
                },
                move |_event| {
                    sink.fetch_add(1, Ordering::Relaxed);
                },
            )
            .await
            .unwrap_err();
        assert_eq!(
            forwarded.load(Ordering::Relaxed),
            0,
            "revoked session must not forward in-flight event"
        );
        match error {
            ClientError::Daemon {
                message,
                code,
                retryable,
                details: Some(details),
                ..
            } => {
                assert_eq!(code, "standalone_dev_profile_revoked");
                assert!(!retryable);
                assert!(message.starts_with("Standalone dev session revoked:"));
                assert!(message.contains("not marked fake-only"));
                assert!(!message.contains("refusing to start"));
                assert_eq!(details["job_id"], "job-in-flight");
                assert_eq!(details["response_received"], false);
            }
            other => panic!("expected standalone_dev_profile_revoked error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn selection_change_after_local_response_preserves_completed_response_and_retires_connection(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let state_path = dir.path().join("client-connection.json");
        mxr_config::connection_state::update(&state_path, None, |state| {
            state.generation = 1;
            Ok(())
        })
        .unwrap();

        let workspace = mxr_protocol::ArchiveWorkspaceData {
            workspace_id: "local-workspace".into(),
            recovery_generation: "epoch-1".into(),
        };
        let expected_message_id = mxr_core::id::MessageId::new();
        let server_message_id = expected_message_id.clone();
        let server_state_path = state_path.clone();
        let server_workspace = workspace.clone();
        let _server = spawn_fake_daemon(&sock, Vec::new(), move |message| match &message.payload {
            IpcPayload::Request(Request::GetStatus) => Some(Response::Ok {
                data: serde_json::from_value(serde_json::json!({
                    "kind": "Status",
                    "uptime_secs": 0,
                    "accounts": [],
                    "total_messages": 0,
                    "protocol_version": mxr_protocol::IPC_PROTOCOL_VERSION,
                    "workspace_owner_supported": true,
                    "send_outcome_supported": true,
                    "draft_revision_supported": true,
                }))
                .unwrap(),
            }),
            IpcPayload::Request(Request::GetArchiveWorkspace) => Some(Response::Ok {
                data: ResponseData::ArchiveWorkspace {
                    workspace: server_workspace.clone(),
                },
            }),
            IpcPayload::Request(Request::SendStoredDraft { .. }) => {
                mxr_config::connection_state::update(&server_state_path, Some(1), |state| {
                    state.generation = 2;
                    Ok(())
                })
                .unwrap();
                Some(Response::Ok {
                    data: ResponseData::SendReceipt {
                        local_message_id: server_message_id.clone(),
                        provider_message_id: Some("provider-msg-1".into()),
                        rfc2822_message_id: "<msg-1@example.com>".into(),
                    },
                })
            }
            _ => None,
        })
        .await;

        let mut conn = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .unwrap()
            .with_selection_generation(1);
        conn.selection_state_path = Some(state_path);
        conn.selection_poll_interval = Some(Duration::from_secs(60));

        let send_request = Request::SendStoredDraft {
            draft_id: mxr_core::DraftId::new(),
            send_identity: Some(mxr_core::SendIdentity {
                operation_id: "op-completed".into(),
                expected_revision: 4,
            }),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        };
        let response = conn
            .request_owned(send_request, &workspace)
            .await
            .expect("completed local response must not be discarded after selection change");
        match response {
            ResponseData::SendReceipt {
                local_message_id,
                provider_message_id,
                rfc2822_message_id,
            } => {
                assert_eq!(local_message_id, expected_message_id);
                assert_eq!(provider_message_id.as_deref(), Some("provider-msg-1"));
                assert_eq!(rfc2822_message_id, "<msg-1@example.com>");
            }
            other => panic!("expected SendReceipt, got {other:?}"),
        }

        let follow_up_error = conn
            .request(Request::Ping)
            .await
            .expect_err("retired connection must reject subsequent requests");
        assert!(
            follow_up_error
                .to_string()
                .contains("Saved connection changed"),
            "{follow_up_error}"
        );
    }

    #[tokio::test]
    async fn selection_change_mid_flight_before_response_returns_recovery_error_with_operation_identity(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("mxr.sock");
        let state_path = dir.path().join("client-connection.json");
        mxr_config::connection_state::update(&state_path, None, |state| {
            state.generation = 1;
            Ok(())
        })
        .unwrap();

        let workspace = mxr_protocol::ArchiveWorkspaceData {
            workspace_id: "local-workspace".into(),
            recovery_generation: "epoch-1".into(),
        };
        let (arrived_tx, arrived_rx) = tokio::sync::oneshot::channel();
        let arrived_tx = Arc::new(std::sync::Mutex::new(Some(arrived_tx)));
        let server_workspace = workspace.clone();
        let _server = spawn_fake_daemon(&sock, Vec::new(), move |message| match &message.payload {
            IpcPayload::Request(Request::GetStatus) => Some(Response::Ok {
                data: serde_json::from_value(serde_json::json!({
                    "kind": "Status",
                    "uptime_secs": 0,
                    "accounts": [],
                    "total_messages": 0,
                    "protocol_version": mxr_protocol::IPC_PROTOCOL_VERSION,
                    "workspace_owner_supported": true,
                    "send_outcome_supported": true,
                    "draft_revision_supported": true,
                }))
                .unwrap(),
            }),
            IpcPayload::Request(Request::GetArchiveWorkspace) => Some(Response::Ok {
                data: ResponseData::ArchiveWorkspace {
                    workspace: server_workspace.clone(),
                },
            }),
            IpcPayload::Request(Request::SendStoredDraft { .. }) => {
                let tx = arrived_tx.lock().unwrap().take();
                if let Some(tx) = tx {
                    let _ = tx.send(());
                }
                None
            }
            _ => None,
        })
        .await;

        let mut conn = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .unwrap()
            .with_selection_generation(1);
        conn.selection_state_path = Some(state_path.clone());
        conn.selection_poll_interval = Some(Duration::from_millis(20));

        let draft_id = mxr_core::DraftId::new();
        let send_request = Request::SendStoredDraft {
            draft_id: draft_id.clone(),
            send_identity: Some(mxr_core::SendIdentity {
                operation_id: "op-midflight".into(),
                expected_revision: 7,
            }),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        };
        let switcher = tokio::spawn(async move {
            arrived_rx.await.unwrap();
            mxr_config::connection_state::update(&state_path, Some(1), |state| {
                state.generation = 2;
                Ok(())
            })
            .unwrap();
        });

        let error = tokio::time::timeout(
            Duration::from_secs(5),
            conn.request_owned(send_request, &workspace),
        )
        .await
        .expect("mid-flight selection change must unblock request")
        .expect_err("mid-flight selection change must return recovery error");
        switcher.await.unwrap();

        match error {
            ClientError::Daemon {
                message,
                code,
                retryable,
                details: Some(details),
                ..
            } => {
                assert_eq!(code, "selection_changed_after_request");
                assert!(!retryable);
                assert!(message.contains("may have applied"), "{message}");
                assert!(message.contains("operation identity"), "{message}");
                assert_eq!(details["response_received"], false);
                assert_eq!(
                    details["original_workspace"]["workspace_id"],
                    "local-workspace"
                );
                assert_eq!(details["draft_id"], serde_json::json!(draft_id));
                assert_eq!(details["send_identity"]["operation_id"], "op-midflight");
                assert_eq!(details["send_identity"]["expected_revision"], 7);
            }
            other => panic!("expected selection_changed_after_request error, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod draft_revision_compatibility_tests {
    use super::*;
    use crate::tests::accept_declaration;
    use futures::{SinkExt, StreamExt};
    use mxr_core::AccountId;
    use tokio::net::UnixListener;

    #[tokio::test]
    async fn legacy_daemon_is_readable_but_receives_no_unconditional_delete() {
        let dir = tempfile::tempdir().expect("compatibility test fixture");
        let sock = dir.path().join("legacy.sock");
        let listener = UnixListener::bind(&sock).expect("compatibility test fixture");
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("compatibility test fixture");
            let mut framed = Framed::new(stream, IpcCodec::new());
            accept_declaration(&mut framed).await;
            let first = framed
                .next()
                .await
                .expect("compatibility test fixture")
                .expect("compatibility test fixture");
            assert!(matches!(first.payload, IpcPayload::Request(Request::Ping)));
            framed
                .send(IpcMessage {
                    expected_workspace: None,
                    id: first.id,
                    source: ClientKind::Daemon,
                    payload: IpcPayload::Response(Response::Ok {
                        data: ResponseData::Pong,
                    }),
                })
                .await
                .expect("compatibility test fixture");
            let negotiation = framed
                .next()
                .await
                .expect("compatibility test fixture")
                .expect("compatibility test fixture");
            assert!(matches!(
                negotiation.payload,
                IpcPayload::Request(Request::GetStatus)
            ));
            framed
                .send(IpcMessage {
                    expected_workspace: None,
                    id: negotiation.id,
                    source: ClientKind::Daemon,
                    payload: IpcPayload::Response(Response::Ok {
                        data: ResponseData::Accounts { accounts: vec![] },
                    }),
                })
                .await
                .expect("compatibility test fixture");
            assert!(
                tokio::time::timeout(Duration::from_millis(30), framed.next())
                    .await
                    .is_err()
            );
        });
        let mut connection = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .expect("compatibility test fixture");
        assert!(matches!(
            connection
                .request(Request::Ping)
                .await
                .expect("compatibility test fixture"),
            ResponseData::Pong
        ));
        let response = connection
            .capture_workspace()
            .await
            .expect_err("legacy has no owner capability");
        assert!(matches!(
            response,
            ClientError::Daemon { ref code, .. } if code == "workspace_owner_unsupported"
        ));
        server.await.expect("compatibility test fixture");
        let _ = AccountId::new();
    }
    #[tokio::test]
    async fn legacy_daemon_receives_no_reviewed_send_without_outcome_capability() {
        let dir = tempfile::tempdir().expect("send compatibility fixture");
        let sock = dir.path().join("legacy-send.sock");
        let listener = UnixListener::bind(&sock).expect("send compatibility fixture");
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("send compatibility fixture");
            let mut framed = Framed::new(stream, IpcCodec::new());
            accept_declaration(&mut framed).await;
            let request = framed
                .next()
                .await
                .expect("send compatibility fixture")
                .expect("send compatibility fixture");
            assert!(matches!(
                request.payload,
                IpcPayload::Request(Request::GetStatus)
            ));
            framed
                .send(IpcMessage {
                    expected_workspace: None,
                    id: request.id,
                    source: ClientKind::Daemon,
                    payload: IpcPayload::Response(Response::Ok {
                        data: ResponseData::Ack,
                    }),
                })
                .await
                .expect("send compatibility fixture");
            assert!(
                tokio::time::timeout(Duration::from_millis(100), framed.next())
                    .await
                    .is_err()
            );
        });
        let mut connection = IpcConnection::connect(&sock, ClientKind::Cli)
            .await
            .expect("send compatibility fixture");
        let response = connection
            .capture_workspace()
            .await
            .expect_err("legacy has no owner capability");
        assert!(matches!(
            response,
            ClientError::Daemon { ref code, .. } if code == "workspace_owner_unsupported"
        ));
        server.await.expect("send compatibility fixture");
    }

    #[test]
    fn protocol_and_version_match_accepts_separate_binary_and_rejects_drift() {
        let matching = DaemonIdentity {
            protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
            daemon_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            daemon_build_id: Some("other-binary".to_string()),
            daemon_pid: Some(42),
        };
        assert!(matching.matches_protocol_and_version());
        assert!(!matching.matches_current_binary());

        let wrong_protocol = DaemonIdentity {
            protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION.saturating_add(1),
            ..matching.clone()
        };
        assert!(!wrong_protocol.matches_protocol_and_version());

        let wrong_version = DaemonIdentity {
            daemon_version: Some("0.0.0-mismatch".to_string()),
            ..matching.clone()
        };
        assert!(!wrong_version.matches_protocol_and_version());

        let sock = std::path::Path::new("/tmp/dev.sock");
        let pid_file = std::path::Path::new("/tmp/dev/daemon.pid");
        let id_file = std::path::Path::new("/tmp/dev/daemon.identity");
        let matching_record = crate::daemon_process::DaemonIdentity {
            pid: 42,
            started_at: "1".into(),
            exe: "/tmp/mxr".into(),
            instance: mxr_config::app_instance_name(),
            config_dir: mxr_config::config_dir(),
            data_dir: mxr_config::data_dir(),
            fake_only_accounts: true,
        };
        assert!(validate_standalone_dev_identity(
            sock,
            &matching,
            Some(42),
            pid_file,
            Some(&matching_record),
            id_file,
            Some("1"),
        )
        .is_ok());

        let reused_pid_err = validate_standalone_dev_identity(
            sock,
            &matching,
            Some(42),
            pid_file,
            Some(&matching_record),
            id_file,
            Some("999"),
        )
        .expect_err("reused pid with different start time must fail")
        .to_string();
        assert!(reused_pid_err.contains("start time"));

        let version_err = validate_standalone_dev_identity(
            sock,
            &wrong_version,
            Some(42),
            pid_file,
            Some(&matching_record),
            id_file,
            Some("1"),
        )
        .expect_err("version mismatch must fail")
        .to_string();
        assert!(version_err.contains("0.0.0-mismatch"));
        assert!(version_err.contains(env!("CARGO_PKG_VERSION")));

        let inherited_socket_err = validate_standalone_dev_identity(
            sock,
            &matching,
            None,
            pid_file,
            Some(&matching_record),
            id_file,
            Some("1"),
        )
        .expect_err("missing isolated pid file must fail")
        .to_string();
        assert!(inherited_socket_err.contains("daemon.pid"));

        let wrong_pid_err = validate_standalone_dev_identity(
            sock,
            &matching,
            Some(99),
            pid_file,
            Some(&matching_record),
            id_file,
            Some("1"),
        )
        .expect_err("mismatched daemon pid must fail")
        .to_string();
        assert!(wrong_pid_err.contains("42"));

        let missing_identity_err = validate_standalone_dev_identity(
            sock,
            &matching,
            Some(42),
            pid_file,
            None,
            id_file,
            Some("1"),
        )
        .expect_err("missing daemon identity record must fail")
        .to_string();
        assert!(missing_identity_err.contains("daemon.identity"));

        let foreign_config_record = crate::daemon_process::DaemonIdentity {
            config_dir: std::path::PathBuf::from("/some/other/production/config"),
            ..matching_record.clone()
        };
        let foreign_config_err = validate_standalone_dev_identity(
            sock,
            &matching,
            Some(42),
            pid_file,
            Some(&foreign_config_record),
            id_file,
            Some("1"),
        )
        .expect_err("mismatched MXR_CONFIG_DIR must fail")
        .to_string();
        assert!(foreign_config_err.contains("MXR_CONFIG_DIR"));

        let cached_real_record = crate::daemon_process::DaemonIdentity {
            fake_only_accounts: false,
            ..matching_record
        };
        let cached_real_err = validate_standalone_dev_identity(
            sock,
            &matching,
            Some(42),
            pid_file,
            Some(&cached_real_record),
            id_file,
            Some("1"),
        )
        .expect_err("non-fake-only profile must fail")
        .to_string();
        assert!(cached_real_err.contains("fake-only"));

        let fake_account = mxr_protocol::AccountSummaryData {
            account_id: mxr_core::AccountId::from_provider_id("fake", "synthetic@example.com"),
            key: Some("synthetic".into()),
            name: "Synthetic".into(),
            email: "synthetic@example.com".into(),
            provider_kind: "fake".into(),
            sync_kind: Some("fake".into()),
            send_kind: Some("fake".into()),
            enabled: true,
            is_default: true,
            source: mxr_protocol::AccountSourceData::Runtime,
            editable: mxr_protocol::AccountEditModeData::RuntimeOnly,
            sync: None,
            send: None,
            capabilities: mxr_protocol::AccountCapabilitiesData::default(),
            identity: None,
        };
        assert!(
            validate_standalone_dev_accounts(sock, std::slice::from_ref(&fake_account)).is_ok()
        );
        assert!(validate_standalone_dev_accounts(sock, &[]).is_err());

        let real_account = mxr_protocol::AccountSummaryData {
            provider_kind: "gmail".into(),
            sync_kind: Some("gmail".into()),
            send_kind: Some("gmail".into()),
            ..fake_account.clone()
        };
        assert!(validate_standalone_dev_accounts(sock, &[real_account]).is_err());

        let hybrid_smtp_account = mxr_protocol::AccountSummaryData {
            send_kind: Some("smtp".into()),
            ..fake_account
        };
        assert!(validate_standalone_dev_accounts(sock, &[hybrid_smtp_account]).is_err());

        assert!(validate_standalone_dev_request(&Request::Ping).is_ok());
        let gmail_cfg = mxr_protocol::AccountConfigData {
            key: "work".into(),
            name: "Work".into(),
            email: "work@example.com".into(),
            enabled: true,
            sync: Some(mxr_protocol::AccountSyncConfigData::Gmail {
                credential_source: mxr_protocol::GmailCredentialSourceData::Bundled,
                client_id: "id".into(),
                client_secret: None,
                token_ref: "tok".into(),
            }),
            send: Some(mxr_protocol::AccountSendConfigData::Gmail),
            is_default: false,
            color: None,
            tag: None,
        };
        assert!(
            validate_standalone_dev_request(&Request::UpsertAccountConfig {
                account: gmail_cfg.clone(),
            })
            .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::AuthorizeAccountConfig {
                account: gmail_cfg.clone(),
                reauthorize: false,
            })
            .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::TestAccountConfig {
                account: gmail_cfg.clone(),
            })
            .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::RepairAccountConfig {
                account: gmail_cfg.clone(),
            })
            .is_err()
        );
        assert!(validate_standalone_dev_request(&Request::StartAuthSession {
            account: gmail_cfg,
            reauthorize: false,
            flow: mxr_protocol::AuthFlowData::default(),
            redirect_port: None,
        })
        .is_err());
        let fake_cfg = mxr_protocol::AccountConfigData {
            key: "synthetic".into(),
            name: "Synthetic".into(),
            email: "synthetic@example.com".into(),
            enabled: true,
            sync: Some(mxr_protocol::AccountSyncConfigData::Fake),
            send: Some(mxr_protocol::AccountSendConfigData::Fake),
            is_default: true,
            color: None,
            tag: None,
        };
        assert!(
            validate_standalone_dev_request(&Request::UpsertAccountConfig {
                account: fake_cfg.clone(),
            })
            .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::TestAccountConfig { account: fake_cfg })
                .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::SetAccountIdentity {
                key: "synthetic".into(),
                color: Some(mxr_core::AccountColor::Amber),
                tag: Some("dev".into()),
                dry_run: false,
            })
            .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::SetDefaultAccount {
                key: "synthetic".into(),
            })
            .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::DisableAccountConfig {
                key: "synthetic".into(),
            })
            .is_err()
        );
        assert!(
            validate_standalone_dev_request(&Request::RemoveAccountConfig {
                key: "synthetic".into(),
                purge_local_data: false,
                dry_run: true,
            })
            .is_err()
        );
    }
}

fn validate_standalone_dev_profile_record<'a>(
    record: Option<&'a crate::daemon_process::DaemonIdentity>,
    identity_file: &Path,
) -> Result<&'a crate::daemon_process::DaemonIdentity, ClientError> {
    let Some(record) = record else {
        return Err(ClientError::DaemonIncompatible {
            message: format!(
                "refusing to start standalone dev client: no development daemon identity record found at {}",
                identity_file.display()
            ),
        });
    };
    if !record.describes_our_profile() {
        return Err(ClientError::DaemonIncompatible {
            message: format!(
                "refusing to start standalone dev client: daemon identity at {} belongs to instance {:?}, config {}, data {}; check MXR_INSTANCE, MXR_CONFIG_DIR, and MXR_DATA_DIR",
                identity_file.display(),
                record.instance,
                record.config_dir.display(),
                record.data_dir.display()
            ),
        });
    }
    if !record.fake_only_accounts {
        return Err(ClientError::DaemonIncompatible {
            message: format!(
                "refusing to start standalone dev client: daemon identity at {} is not marked fake-only (cached or configured non-fake accounts exist)",
                identity_file.display()
            ),
        });
    }
    Ok(record)
}

fn validate_standalone_dev_identity(
    path: &Path,
    identity: &DaemonIdentity,
    expected_pid: Option<u32>,
    pid_file: &Path,
    record: Option<&crate::daemon_process::DaemonIdentity>,
    identity_file: &Path,
    actual_started_at: Option<&str>,
) -> Result<(), ClientError> {
    if identity.protocol_version != mxr_protocol::IPC_PROTOCOL_VERSION {
        return Err(ClientError::DaemonIncompatible {
            message: supervised_message(
                path,
                &format!(
                    "the running development daemon is incompatible: this client requires IPC protocol {}; daemon uses {}. Rebuild and restart the development daemon",
                    mxr_protocol::IPC_PROTOCOL_VERSION,
                    identity.protocol_version
                ),
            ),
        });
    }
    let expected_version = env!("CARGO_PKG_VERSION");
    if identity.daemon_version.as_deref() != Some(expected_version) {
        let actual = identity.daemon_version.as_deref().unwrap_or("unknown");
        return Err(ClientError::DaemonIncompatible {
            message: supervised_message(
                path,
                &format!(
                    "the running development daemon is version {actual}, expected {expected_version}. Rebuild and restart the development daemon"
                ),
            ),
        });
    }
    let record = validate_standalone_dev_profile_record(record, identity_file)?;
    match (identity.daemon_pid, expected_pid) {
        (Some(actual_pid), Some(expected)) if actual_pid == expected && actual_pid == record.pid => {
            if actual_started_at != Some(record.started_at.as_str()) {
                return Err(ClientError::DaemonIncompatible {
                    message: supervised_message(
                        path,
                        &format!(
                            "refusing to connect standalone dev client: daemon pid {actual_pid} start time {actual_started_at:?} does not match identity record {:?} in {}",
                            record.started_at,
                            identity_file.display()
                        ),
                    ),
                });
            }
            Ok(())
        }
        (actual_pid, expected) => Err(ClientError::DaemonIncompatible {
            message: supervised_message(
                path,
                &format!(
                    "refusing to connect standalone dev client: daemon pid {actual_pid:?} does not match isolated profile pid {expected:?} in {} and identity pid {:?} in {}",
                    pid_file.display(),
                    Some(record.pid),
                    identity_file.display()
                ),
            ),
        }),
    }
}

fn validate_standalone_dev_request(request: &Request) -> Result<(), ClientError> {
    if selected_daemon::requires_local_account_setup(request) {
        return Err(ClientError::DaemonIncompatible {
            message:
                "standalone dev client refuses account configuration mutations; manage accounts with the mxr binary"
                    .into(),
        });
    }
    Ok(())
}

fn validate_standalone_dev_accounts(
    path: &Path,
    accounts: &[mxr_protocol::AccountSummaryData],
) -> Result<(), ClientError> {
    if accounts.is_empty() {
        return Err(ClientError::DaemonIncompatible {
            message: supervised_message(
                path,
                "refusing to connect standalone dev client: development daemon has no fake accounts configured",
            ),
        });
    }
    let has_non_fake = accounts.iter().any(|account| {
        account.provider_kind != "fake"
            || account
                .sync_kind
                .as_deref()
                .is_some_and(|kind| kind != "fake")
            || account
                .send_kind
                .as_deref()
                .is_some_and(|kind| kind != "fake")
    });
    if has_non_fake {
        return Err(ClientError::DaemonIncompatible {
            message: supervised_message(
                path,
                "refusing to connect standalone dev client: daemon serves non-fake accounts; use an isolated fake profile",
            ),
        });
    }
    Ok(())
}

fn workspace_error(code: &str, message: &str) -> ClientError {
    ClientError::Daemon {
        message: message.into(),
        kind: mxr_protocol::IpcErrorKind::InvalidRequest,
        code: code.into(),
        retryable: false,
        details: None,
    }
}

#[cfg(test)]
mod workspace_owner_tests;

#[cfg(test)]
mod connection_profile_tests;

#[cfg(test)]
mod handshake_tests;

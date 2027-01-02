//! One resolved target is reused for every connection in a client session.
use crate::connection::{
    daemon_autostart_enabled, standalone_dev_client_enabled, ClientError, IpcConnection,
};
use crate::TransportAddr;
use mxr_protocol::{
    is_ipc_protocol_compatible, ClientKind, Request, ResponseData, IPC_PROTOCOL_VERSION,
    MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
};
use mxr_transport::{CmdConnector, Connector, TcpConnector, UnixConnector};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

pub const SELECTION_CHANGED_MESSAGE: &str = "Saved connection changed. Close and reopen this client. Retained drafts and operation outcomes still belong to their original workspace.";

/// How closely a local daemon must match the program that connects to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuildCheck {
    /// Any daemon with a protocol this crate can speak.
    Protocol,
    /// This program is mxr itself: a supervised daemon must be the same build.
    SameProgram,
}

fn validate_daemon_protocol(protocol_version: Option<u32>) -> Result<(), ClientError> {
    match protocol_version {
        Some(version) if version >= MIN_COMPATIBLE_IPC_PROTOCOL_VERSION => Ok(()),
        Some(version) => Err(ClientError::DaemonIncompatible {
            message: format!("This client supports IPC protocol {MIN_COMPATIBLE_IPC_PROTOCOL_VERSION} and later; the daemon uses {version}. Upgrade mxr and restart its daemon"),
        }),
        None => Err(ClientError::DaemonIncompatible {
            message: "The daemon did not report which protocol it uses; upgrade mxr and restart its daemon".into(),
        }),
    }
}

const SETUP_TIMEOUT: Duration = Duration::from_secs(30);
const OWN_HOST_TIMEOUT: Duration = Duration::from_secs(2);
const SETUP_TIMEOUT_MESSAGE: &str =
    "connect/authentication/declaration/status handshake timed out after 30 seconds";

#[derive(Clone)]
pub struct SelectedDaemonTarget {
    address: TransportAddr,
    token: Option<String>,
    generation: Option<u64>,
    saved: Option<(mxr_config::connection_state::ConnectionRegistration, u64)>,
    saved_route: Arc<OnceLock<SavedRoute>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SavedRoute {
    OwnHost,
    Remote,
}

const OWN_HOST_UNAVAILABLE: &str = "This session uses this machine's own mxr daemon, which holds the saved mailbox, and that daemon did not answer. Check the daemon, or reopen this client to choose a connection again";

impl std::fmt::Debug for SelectedDaemonTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectedDaemonTarget")
            .field("address", &self.description())
            .finish_non_exhaustive()
    }
}

impl From<PathBuf> for SelectedDaemonTarget {
    fn from(path: PathBuf) -> Self {
        Self::new(TransportAddr::Unix(path), None)
    }
}

impl SelectedDaemonTarget {
    pub fn new(address: TransportAddr, token: Option<String>) -> Self {
        Self {
            address,
            token,
            saved: None,
            generation: None,
            saved_route: Arc::default(),
        }
    }

    /// Resolve credentials only for TCP. The caller owns its configuration.
    pub fn resolve(
        default_socket: PathBuf,
        token: impl FnOnce() -> Result<Option<String>, std::io::Error>,
    ) -> Result<Self, ClientError> {
        if std::env::var("MXR_DAEMON_ADDR")
            .ok()
            .is_none_or(|value| value.trim().is_empty())
        {
            let state = mxr_config::connection_state::read(&mxr_config::connection_state::path())?;
            if let Some(saved) = state.selected {
                return Ok(Self {
                    address: TransportAddr::Unix(default_socket),
                    token: None,
                    saved: Some((saved, state.generation)),
                    generation: Some(state.generation),
                    saved_route: Arc::default(),
                });
            }
            return Ok(Self {
                address: TransportAddr::Unix(default_socket),
                token: None,
                saved: None,
                generation: Some(state.generation),
                saved_route: Arc::default(),
            });
        }
        let address = TransportAddr::resolve(default_socket)?;
        let token = if matches!(address, TransportAddr::Tcp(_)) {
            token()?
        } else {
            None
        };
        Ok(Self::new(address, token))
    }

    pub fn description(&self) -> String {
        if let Some((saved, _)) = &self.saved {
            return saved.origin.clone();
        }
        match &self.address {
            TransportAddr::Cmd(_) => "cmd://<command hidden>".into(),
            TransportAddr::Unix(path) => format!("unix://{}", path.display()),
            TransportAddr::Tcp(address) => format!("tcp://{address}"),
        }
    }

    pub fn unix_path(&self) -> Option<&Path> {
        if self.saved.is_some() {
            return None;
        }
        match &self.address {
            TransportAddr::Unix(path) => Some(path),
            _ => None,
        }
    }

    pub fn is_paired_remote(&self) -> bool {
        self.saved.is_some()
    }

    pub fn is_remote(&self) -> bool {
        self.unix_path().is_none()
    }

    pub(crate) fn supports_pooled_reads(&self) -> bool {
        !matches!(self.address, TransportAddr::Cmd(_))
    }

    fn connector(&self) -> Box<dyn Connector> {
        match &self.address {
            TransportAddr::Unix(path) => Box::new(UnixConnector::new(path.clone())),
            TransportAddr::Tcp(address) => {
                Box::new(TcpConnector::new(*address, self.token.clone()))
            }
            TransportAddr::Cmd(argv) => Box::new(CmdConnector::new(argv.clone())),
        }
    }

    /// A resolved target is immutable for its session. A deliberate saved
    /// selection change retires it; reconnecting must not revive the old target.
    pub async fn selection_is_current(&self) -> Result<bool, ClientError> {
        let Some(generation) = self.generation else {
            return Ok(true);
        };
        let state = tokio::task::spawn_blocking(|| {
            mxr_config::connection_state::read(&mxr_config::connection_state::path())
        })
        .await
        .map_err(|_| ClientError::Closed)??;
        Ok(state.generation == generation)
    }
    async fn require_current_selection(&self) -> Result<(), ClientError> {
        if !self.selection_is_current().await? {
            return Err(ClientError::SelectionChanged);
        }
        Ok(())
    }

    #[cfg(any(test, feature = "internal"))]
    pub async fn connect(&self, source: ClientKind) -> Result<IpcConnection, ClientError> {
        self.open(source, BuildCheck::SameProgram).await
    }

    pub(crate) async fn open(
        &self,
        source: ClientKind,
        check: BuildCheck,
    ) -> Result<IpcConnection, ClientError> {
        self.require_current_selection().await?;
        crate::remote_connection::schedule_cleanup();
        if let Some((saved, generation)) = &self.saved {
            let connection = self.connect_saved(saved, source).await?;
            self.require_current_selection().await?;
            return Ok(connection.with_selection_generation(*generation));
        }
        if let Some(path) = self.unix_path() {
            let connection = if check == BuildCheck::Protocol && !standalone_dev_client_enabled() {
                let (connection, identity) =
                    IpcConnection::connect_with_identity(path, source).await?;
                validate_daemon_protocol(identity.map(|identity| identity.protocol_version))?;
                connection
            } else if daemon_autostart_enabled() {
                IpcConnection::connect(path, source).await?
            } else {
                IpcConnection::connect_supervised(path, source).await?
            };
            self.require_current_selection().await?;
            return Ok(match self.generation {
                Some(generation) => connection.with_selection_generation(generation),
                None => connection,
            });
        }
        let connector = self.connector();
        let setup = async {
            let mut connection =
                IpcConnection::connect_with_timeout(connector.as_ref(), source, SETUP_TIMEOUT)
                    .await?;
            match connection.request(Request::GetStatus).await? {
                ResponseData::Status { protocol_version, .. }
                    if protocol_version == IPC_PROTOCOL_VERSION
                        || (check == BuildCheck::Protocol
                            && validate_daemon_protocol(Some(protocol_version)).is_ok()) =>
                {
                    connection.selected_remote = true;
                    Ok(connection)
                }
                ResponseData::Status { protocol_version, .. } => Err(self.setup_error(&format!("daemon reports protocol {protocol_version}; this client supports protocol {IPC_PROTOCOL_VERSION}"))),
                _ => Err(self.setup_error("daemon returned an unexpected status response")),
            }
        };
        let connection=tokio::time::timeout(SETUP_TIMEOUT, setup)
            .await
            .map_err(|_| self.setup_error(SETUP_TIMEOUT_MESSAGE))?
            .map_err(|error| {
                let reason = if matches!(error, ClientError::Timeout(_)) {
                    SETUP_TIMEOUT_MESSAGE.to_string()
                } else if matches!(self.address, TransportAddr::Cmd(_))
                    && matches!(error, ClientError::Transport(_))
                {
                    "Cannot open the selected cmd:// daemon bridge; check that its executable is available"
                        .to_string()
                } else {
                    error.to_string()
                };
                self.setup_error(&reason)
            })?;
        self.require_current_selection().await?;
        Ok(connection)
    }

    async fn connect_saved(
        &self,
        saved: &mxr_config::connection_state::ConnectionRegistration,
        source: ClientKind,
    ) -> Result<IpcConnection, ClientError> {
        let chosen = match self.saved_route.get() {
            Some(route) => return self.connect_route(*route, saved, source).await,
            None => match self.connect_own_host(saved, source).await {
                Some(connection) => (SavedRoute::OwnHost, connection),
                None => (
                    SavedRoute::Remote,
                    connect_registration(saved, source).await?,
                ),
            },
        };
        let route = *self.saved_route.get_or_init(|| chosen.0);
        if route == chosen.0 {
            return Ok(chosen.1);
        }
        self.connect_route(route, saved, source).await
    }

    async fn connect_route(
        &self,
        route: SavedRoute,
        saved: &mxr_config::connection_state::ConnectionRegistration,
        source: ClientKind,
    ) -> Result<IpcConnection, ClientError> {
        match route {
            SavedRoute::OwnHost => self
                .connect_own_host(saved, source)
                .await
                .ok_or_else(|| ClientError::Io(std::io::Error::other(OWN_HOST_UNAVAILABLE))),
            SavedRoute::Remote => connect_registration(saved, source).await,
        }
    }

    async fn connect_own_host(
        &self,
        saved: &mxr_config::connection_state::ConnectionRegistration,
        source: ClientKind,
    ) -> Option<IpcConnection> {
        let TransportAddr::Unix(path) = &self.address else {
            return None;
        };
        if saved.host_id.is_empty() || saved.workspace_id.is_empty() {
            return None;
        }
        let attempt = async {
            let mut connection = IpcConnection::connect(path, source).await.ok()?;
            let response = connection
                .request_response_unchecked(
                    Request::GetArchiveWorkspace,
                    |_: mxr_protocol::DaemonEvent| {},
                    None,
                )
                .await
                .ok()?;
            match crate::connection::into_data(response).ok()? {
                ResponseData::ArchiveWorkspace { workspace }
                    if workspace.workspace_id == saved.workspace_id
                        && workspace.recovery_generation == saved.recovery_generation =>
                {
                    Some(connection)
                }
                _ => None,
            }
        };
        tokio::time::timeout(OWN_HOST_TIMEOUT, attempt)
            .await
            .ok()
            .flatten()
    }

    fn setup_error(&self, reason: &str) -> ClientError {
        ClientError::Io(std::io::Error::other(format!("Cannot connect to selected {}: {reason}. Check the selected daemon/bridge and supported IPC protocol {IPC_PROTOCOL_VERSION}; no local daemon was used", self.description())))
    }
}

pub(crate) fn requires_local_account_setup(request: &Request) -> bool {
    matches!(
        request,
        Request::AuthorizeAccountConfig { .. }
            | Request::StartAuthSession { .. }
            | Request::GetAuthSession { .. }
            | Request::CancelAuthSession { .. }
            | Request::CompleteAuthSession { .. }
            | Request::UpsertAccountConfig { .. }
            | Request::SetAccountIdentity { .. }
            | Request::SetDefaultAccount { .. }
            | Request::TestAccountConfig { .. }
            | Request::DiscoverAccountSettings { .. }
            | Request::DisableAccountConfig { .. }
            | Request::RemoveAccountConfig { .. }
            | Request::RepairAccountConfig { .. }
    )
}

fn validate_remote_ready_protocol(
    protocol_version: u32,
    min_protocol_version: Option<u32>,
) -> Result<(), ClientError> {
    let remote_min = min_protocol_version.unwrap_or(protocol_version);
    if is_ipc_protocol_compatible(
        IPC_PROTOCOL_VERSION,
        MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
        protocol_version,
        remote_min,
    ) {
        return Ok(());
    }
    Err(ClientError::Io(std::io::Error::other(format!(
        "Client supports IPC protocol {MIN_COMPATIBLE_IPC_PROTOCOL_VERSION}..={IPC_PROTOCOL_VERSION}; remote host supports {remote_min}..={protocol_version}. Upgrade host and clients to compatible mxr versions; saved selection was preserved"
    ))))
}
pub async fn connect_registration(
    saved: &mxr_config::connection_state::ConnectionRegistration,
    source: ClientKind,
) -> Result<IpcConnection, ClientError> {
    let connector = mxr_transport::WssConnector::new(
        saved.origin.clone(),
        &saved.client_id,
        saved.mail_secret.expose(),
    )?;
    match connect_registration_with(&connector, saved, source).await {
        Err(ClientError::Closed) => {
            let Some(older) = crate::remote_connection::older_host_protocol(&saved.origin).await
            else {
                return Err(ClientError::Closed);
            };
            connect_registration_with(&connector.declaring(older), saved, source).await
        }
        result => result,
    }
}

async fn connect_registration_with(
    connector: &dyn Connector,
    saved: &mxr_config::connection_state::ConnectionRegistration,
    source: ClientKind,
) -> Result<IpcConnection, ClientError> {
    let setup = async {
        let mut connection =
            IpcConnection::connect_with_timeout(connector, source, SETUP_TIMEOUT).await?;
        match connection.request(Request::GetRemoteReady).await? {
            ResponseData::RemoteReady {
                protocol_version,
                min_protocol_version,
                host_id,
                workspace,
                client_id,
                capabilities,
                accepting_mail,
                shutdown_deadline_at,
                boot_id,
                ..
            } => {
                validate_remote_ready_protocol(protocol_version, min_protocol_version)?;
                if client_id == saved.client_id
                    && saved
                        .capabilities
                        .iter()
                        .all(|grant| capabilities.contains(grant))
                    && (saved.host_id.is_empty()
                        || (host_id == saved.host_id
                            && workspace.workspace_id == saved.workspace_id
                            && workspace.recovery_generation == saved.recovery_generation))
                {
                    connection.selected_remote = true;
                    connection.remote_workspace = Some(workspace);
                    connection.remote_registration_identity = Some((host_id, client_id));
                    connection.remote_capabilities = Some(capabilities);
                    if !accepting_mail {
                        connection.remote_shutdown_notice =
                            Some(mxr_protocol::DaemonEvent::ServerStopping {
                                boot_id,
                                deadline_at: shutdown_deadline_at.unwrap_or(0),
                            });
                    }
                    Ok(connection)
                } else {
                    Err(ClientError::Io(std::io::Error::other(
                        "Remote host/workspace/grant identity mismatch; retain work and reconnect explicitly",
                    )))
                }
            }
            _ => Err(ClientError::Io(std::io::Error::other(
                "Remote host/workspace/grant identity mismatch; retain work and reconnect explicitly",
            ))),
        }
    };
    tokio::time::timeout(SETUP_TIMEOUT, setup)
        .await
        .map_err(|_| ClientError::Timeout(SETUP_TIMEOUT))?
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::panic,
        reason = "owned transport fixtures assert directly"
    )]
    use super::*;
    use futures::{SinkExt, StreamExt};
    use mxr_protocol::{IpcCodec, IpcMessage, IpcPayload, Response};
    use tokio::net::TcpListener;
    use tokio_util::codec::Framed;

    fn status(protocol: Option<u32>, capabilities: bool) -> ResponseData {
        let mut value = serde_json::json!({"kind":"Status", "uptime_secs":0, "accounts":[], "total_messages":0, "daemon_version":"older-package", "daemon_build_id":"another-host-build", "workspace_owner_supported": capabilities, "future_optional_field":{"ignored":true}});
        if let Some(protocol) = protocol {
            value["protocol_version"] = protocol.into();
        }
        serde_json::from_value(value).unwrap()
    }
    async fn fixture(
        data: ResponseData,
    ) -> (SelectedDaemonTarget, tokio::task::JoinHandle<Vec<Request>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = SelectedDaemonTarget::new(
            TransportAddr::Tcp(listener.local_addr().unwrap()),
            Some("fixture-token".into()),
        );
        let task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut framed = Framed::new(stream, IpcCodec::new());
            let mut requests = Vec::new();
            while let Some(Ok(message)) = framed.next().await {
                let IpcPayload::Request(request) = message.payload else {
                    panic!("request")
                };
                let response = match &request {
                    Request::Authenticate { token } => {
                        assert_eq!(token, "fixture-token");
                        ResponseData::Authenticated
                    }
                    Request::DeclareClient {
                        kind,
                        protocol_version,
                    } => {
                        assert_eq!(*kind, message.source);
                        assert_eq!(*protocol_version, IPC_PROTOCOL_VERSION);
                        ResponseData::Ack
                    }
                    Request::GetStatus => data.clone(),
                    Request::Ping => ResponseData::Pong,
                    _ => panic!("unexpected business request {request:?}"),
                };
                requests.push(request);
                framed
                    .send(IpcMessage {
                        expected_workspace: None,
                        id: message.id,
                        source: ClientKind::Daemon,
                        payload: IpcPayload::Response(Response::Ok { data: response }),
                    })
                    .await
                    .unwrap();
            }
            requests
        });
        (target, task)
    }

    #[tokio::test]
    async fn authenticates_first_accepts_equal_protocol_build_skew_and_blocks_account_setup() {
        let (target, server) = fixture(status(Some(IPC_PROTOCOL_VERSION), true)).await;
        assert!(!format!("{target:?}").contains("fixture-token"));
        let mut connection = target.connect(ClientKind::Cli).await.unwrap();
        let error = connection
            .request(Request::SetDefaultAccount {
                key: "secret-account".into(),
            })
            .await
            .unwrap_err();
        assert!(error.to_string().contains("unsupported"));
        assert!(matches!(
            connection.request(Request::Ping).await.unwrap(),
            ResponseData::Pong
        ));
        drop(connection);
        let requests = server.await.unwrap();
        assert!(matches!(
            requests.as_slice(),
            [
                Request::Authenticate { .. },
                Request::DeclareClient { .. },
                Request::GetStatus,
                Request::Ping
            ]
        ));
    }

    #[tokio::test]
    async fn missing_older_and_newer_protocol_fail_before_business() {
        for protocol in [
            None,
            Some(IPC_PROTOCOL_VERSION - 1),
            Some(IPC_PROTOCOL_VERSION + 1),
        ] {
            let (target, server) = fixture(status(protocol, true)).await;
            let error = target.connect(ClientKind::Mcp).await.err().unwrap();
            assert!(
                error
                    .to_string()
                    .contains(&format!("supports protocol {IPC_PROTOCOL_VERSION}")),
                "{error}"
            );
            assert!(matches!(
                server.await.unwrap().as_slice(),
                [
                    Request::Authenticate { .. },
                    Request::DeclareClient { .. },
                    Request::GetStatus
                ]
            ));
        }
    }

    #[tokio::test]
    async fn malformed_status_is_rejected_and_missing_capability_cannot_capture_owner() {
        let (target, server) = fixture(ResponseData::Pong).await;
        assert!(target
            .connect(ClientKind::Tui)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("unexpected status"));
        assert_eq!(server.await.unwrap().len(), 3);
        let (target, server) = fixture(status(Some(IPC_PROTOCOL_VERSION), false)).await;
        let mut connection = target.connect(ClientKind::Tui).await.unwrap();
        assert!(connection
            .capture_workspace()
            .await
            .unwrap_err()
            .to_string()
            .contains("workspace"));
        drop(connection);
        assert!(server.await.unwrap().iter().all(|request| matches!(
            request,
            Request::Authenticate { .. } | Request::DeclareClient { .. } | Request::GetStatus
        )));
    }

    fn registration(
        host_id: &str,
        recovery_generation: &str,
    ) -> mxr_config::connection_state::ConnectionRegistration {
        mxr_config::connection_state::ConnectionRegistration {
            capabilities: vec![mxr_core::RemoteCapability::MailRead],
            origin: "https://127.0.0.1:9".into(),
            client_id: "client".into(),
            host_id: host_id.into(),
            workspace_id: "workspace".into(),
            recovery_generation: recovery_generation.into(),
            mail_secret: mxr_core::RemoteSecret::new("mail".into()),
            cleanup_secret: mxr_core::RemoteSecret::new("cleanup".into()),
        }
    }

    async fn own_host(
        saved: mxr_config::connection_state::ConnectionRegistration,
    ) -> (
        SelectedDaemonTarget,
        tokio::task::JoinHandle<Vec<Request>>,
        tempfile::TempDir,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("mxr.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let target = SelectedDaemonTarget {
            address: TransportAddr::Unix(socket),
            token: None,
            generation: None,
            saved_route: Arc::default(),
            saved: Some((
                saved,
                mxr_config::connection_state::read(&mxr_config::connection_state::path())
                    .unwrap()
                    .generation,
            )),
        };
        let task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut framed = Framed::new(stream, IpcCodec::new());
            let mut requests = Vec::new();
            while let Some(Ok(message)) = framed.next().await {
                let IpcPayload::Request(request) = message.payload else {
                    panic!("request")
                };
                let response = match &request {
                    Request::DeclareClient { .. } => ResponseData::Ack,
                    Request::GetArchiveWorkspace => ResponseData::ArchiveWorkspace {
                        workspace: mxr_protocol::ArchiveWorkspaceData {
                            workspace_id: "workspace".into(),
                            recovery_generation: "generation".into(),
                        },
                    },
                    Request::Ping => ResponseData::Pong,
                    _ => panic!("unexpected request {request:?}"),
                };
                requests.push(request);
                framed
                    .send(IpcMessage {
                        expected_workspace: None,
                        id: message.id,
                        source: ClientKind::Daemon,
                        payload: IpcPayload::Response(Response::Ok { data: response }),
                    })
                    .await
                    .unwrap();
            }
            requests
        });
        (target, task, dir)
    }

    #[tokio::test]
    async fn own_daemon_holding_the_saved_mailbox_serves_the_selection_locally() {
        let (target, server, _dir) = own_host(registration("host", "generation")).await;
        let mut connection = target.connect(ClientKind::Cli).await.unwrap();
        assert!(!connection.is_paired_remote());
        assert!(matches!(
            connection.request(Request::Ping).await.unwrap(),
            ResponseData::Pong
        ));
        drop(connection);
        assert!(matches!(
            server.await.unwrap().as_slice(),
            [
                Request::DeclareClient { .. },
                Request::GetArchiveWorkspace,
                Request::Ping
            ]
        ));
    }

    #[tokio::test]
    async fn own_daemon_with_another_recovery_generation_leaves_the_remote_in_charge() {
        let (target, server, _dir) = own_host(registration("host", "restored")).await;
        let error = target.connect(ClientKind::Cli).await.err().unwrap();
        assert!(!matches!(error, ClientError::Connect { .. }), "{error}");
        assert!(matches!(
            server.await.unwrap().as_slice(),
            [Request::DeclareClient { .. }, Request::GetArchiveWorkspace]
        ));
    }

    #[tokio::test]
    async fn a_session_on_its_own_daemon_never_switches_to_the_remote() {
        let (target, server, _dir) = own_host(registration("host", "generation")).await;
        let reconnect = target.clone();
        drop(target.connect(ClientKind::Tui).await.unwrap());
        server.await.unwrap();
        let error = reconnect.connect(ClientKind::Tui).await.err().unwrap();
        assert!(error.to_string().contains(OWN_HOST_UNAVAILABLE), "{error}");
    }

    #[tokio::test]
    async fn registration_without_host_identity_never_asks_the_local_daemon() {
        let (target, server, _dir) = own_host(registration("", "generation")).await;
        assert!(target.connect(ClientKind::Cli).await.is_err());
        assert!(!server.is_finished());
        server.abort();
    }

    #[tokio::test]
    async fn unavailable_cmd_does_not_surface_private_arguments() {
        let target = SelectedDaemonTarget::new(
            TransportAddr::Cmd(vec![
                "/missing-mxr-fixture-program".into(),
                "PRIVATE_ARG_SENTINEL".into(),
            ]),
            None,
        );
        let error = target
            .connect(ClientKind::Cli)
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("selected cmd://"));
        assert!(!error.contains("PRIVATE_ARG_SENTINEL"));
        assert!(!error.contains("missing-mxr-fixture-program"));
    }
    async fn paired_remote_fixture(
        saved_capabilities: Vec<mxr_core::RemoteCapability>,
        host_capabilities: Vec<mxr_core::RemoteCapability>,
    ) -> IpcConnection {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let connector = TcpConnector::new(listener.local_addr().unwrap(), None);
        let mut saved = registration("host", "generation");
        saved.capabilities = saved_capabilities;
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut framed = Framed::new(stream, IpcCodec::new());
            while let Some(Ok(message)) = framed.next().await {
                let IpcPayload::Request(request) = message.payload else {
                    panic!("request")
                };
                let data = match request {
                    Request::DeclareClient { .. } => ResponseData::Ack,
                    Request::GetRemoteReady => ResponseData::RemoteReady {
                        protocol_version: IPC_PROTOCOL_VERSION,
                        min_protocol_version: Some(MIN_COMPATIBLE_IPC_PROTOCOL_VERSION),
                        host_id: "host".into(),
                        client_id: "client".into(),
                        workspace: mxr_protocol::ArchiveWorkspaceData {
                            workspace_id: "workspace".into(),
                            recovery_generation: "generation".into(),
                        },
                        capabilities: host_capabilities.clone(),
                        accepting_mail: true,
                        shutdown_deadline_at: None,
                        boot_id: "boot".into(),
                        attachment_transfer_supported: true,
                        draft_attachment_upload_supported: true,
                        draft_revision_supported: true,
                        send_outcome_supported: true,
                    },
                    other => panic!("unexpected request {other:?}"),
                };
                framed
                    .send(IpcMessage {
                        expected_workspace: None,
                        id: message.id,
                        source: ClientKind::Daemon,
                        payload: IpcPayload::Response(Response::Ok { data }),
                    })
                    .await
                    .unwrap();
            }
        });
        let connection = connect_registration_with(&connector, &saved, ClientKind::Tui)
            .await
            .unwrap();
        server.abort();
        connection
    }

    #[tokio::test]
    async fn remote_capability_accessors_distinguish_local_read_only_and_full_grants() {
        use mxr_core::RemoteCapability::{MailAi, MailRead, MailSend, MailTriage};

        let (target, server, _dir) = own_host(registration("host", "generation")).await;
        let local = target.connect(ClientKind::Tui).await.unwrap();
        assert!(!local.is_paired_remote());
        assert_eq!(local.remote_capabilities(), None);
        for cap in [MailRead, MailTriage, MailSend, MailAi] {
            assert!(local.has_remote_capability(cap));
        }
        drop(local);
        server.await.unwrap();

        let read_only = paired_remote_fixture(vec![MailRead], vec![MailRead]).await;
        assert!(read_only.is_paired_remote());
        assert_eq!(read_only.remote_capabilities(), Some([MailRead].as_slice()));
        assert!(read_only.has_remote_capability(MailRead));
        assert!(!read_only.has_remote_capability(MailTriage));
        assert!(!read_only.has_remote_capability(MailSend));
        assert!(!read_only.has_remote_capability(MailAi));

        let full_grants = vec![MailRead, MailTriage, MailSend, MailAi];
        let full = paired_remote_fixture(full_grants.clone(), full_grants.clone()).await;
        assert!(full.is_paired_remote());
        assert_eq!(full.remote_capabilities(), Some(full_grants.as_slice()));
        for cap in [MailRead, MailTriage, MailSend, MailAi] {
            assert!(full.has_remote_capability(cap));
        }
    }

    #[test]
    fn remote_ready_protocol_negotiation_accepts_overlapping_ranges_and_explains_mismatches() {
        assert!(validate_remote_ready_protocol(
            IPC_PROTOCOL_VERSION,
            Some(MIN_COMPATIBLE_IPC_PROTOCOL_VERSION)
        )
        .is_ok());
        assert!(validate_remote_ready_protocol(IPC_PROTOCOL_VERSION, None).is_ok());
        assert!(validate_remote_ready_protocol(
            IPC_PROTOCOL_VERSION + 1,
            Some(IPC_PROTOCOL_VERSION)
        )
        .is_ok());

        let legacy_mismatch = validate_remote_ready_protocol(IPC_PROTOCOL_VERSION + 1, None)
            .unwrap_err()
            .to_string();
        assert!(legacy_mismatch.contains(&format!(
            "{MIN_COMPATIBLE_IPC_PROTOCOL_VERSION}..={IPC_PROTOCOL_VERSION}"
        )));
        assert!(legacy_mismatch.contains(&format!(
            "{}..={}",
            IPC_PROTOCOL_VERSION + 1,
            IPC_PROTOCOL_VERSION + 1
        )));

        let disjoint_mismatch = validate_remote_ready_protocol(
            IPC_PROTOCOL_VERSION + 3,
            Some(IPC_PROTOCOL_VERSION + 1),
        )
        .unwrap_err()
        .to_string();
        assert!(disjoint_mismatch.contains(&format!(
            "{}..={}",
            IPC_PROTOCOL_VERSION + 1,
            IPC_PROTOCOL_VERSION + 3
        )));
        assert!(disjoint_mismatch.contains("saved selection was preserved"));
    }
}

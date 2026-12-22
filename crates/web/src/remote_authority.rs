use axum::http::StatusCode;
use mxr_client::{ClientError, IpcConnection};
use mxr_core::RemoteSecret;
use mxr_protocol::{
    ClientKind, IpcErrorKind, RemoteRequest, RemoteResponse, Request, Response, ResponseData,
};
use sha2::Digest;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

const MAX_IDLE: usize = 8;
const MAX_CACHE_ENTRIES: usize = 1024;
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_AUTH_TTL: Duration = Duration::from_secs(5);
const DEFAULT_TOUCH_INTERVAL: Duration = Duration::from_secs(20);

type SecretHash = [u8; 32];
type AuthKey = (String, SecretHash);
type TouchKey = (String, SecretHash, String, String);

struct AuthEntry {
    owner_client_id: Option<String>,
    expires_at: Instant,
}

pub(crate) struct RemoteAuthority {
    socket: PathBuf,
    idle: Mutex<Vec<IpcConnection>>,
    auth_cache: Mutex<HashMap<AuthKey, AuthEntry>>,
    touch_cache: Mutex<HashMap<TouchKey, Instant>>,
    auth_ttl: Duration,
    touch_interval: Duration,
}

impl RemoteAuthority {
    pub(crate) fn new(socket: PathBuf) -> Arc<Self> {
        Self::with_ttls(socket, DEFAULT_AUTH_TTL, DEFAULT_TOUCH_INTERVAL)
    }

    pub(crate) fn with_ttls(
        socket: PathBuf,
        auth_ttl: Duration,
        touch_interval: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            socket,
            idle: Mutex::new(Vec::new()),
            auth_cache: Mutex::new(HashMap::new()),
            touch_cache: Mutex::new(HashMap::new()),
            auth_ttl,
            touch_interval,
        })
    }

    pub(crate) fn socket(&self) -> &Path {
        &self.socket
    }

    fn lock_idle(&self) -> MutexGuard<'_, Vec<IpcConnection>> {
        self.idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_auth(&self) -> MutexGuard<'_, HashMap<AuthKey, AuthEntry>> {
        self.auth_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_touch(&self) -> MutexGuard<'_, HashMap<TouchKey, Instant>> {
        self.touch_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn checkout(&self) -> Option<IpcConnection> {
        self.lock_idle().pop()
    }

    fn release(&self, connection: IpcConnection) {
        let mut idle = self.lock_idle();
        if idle.len() < MAX_IDLE {
            idle.push(connection);
        }
    }

    pub(crate) async fn call(&self, request: Request) -> Result<Response, StatusCode> {
        let (mut connection, from_pool) = match self.checkout() {
            Some(connection) => (connection, true),
            None => match IpcConnection::connect_supervised(&self.socket, ClientKind::Web).await {
                Ok(connection) => (connection, false),
                Err(_) => {
                    self.invalidate_all();
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
            },
        };
        match connection
            .request_response(request.clone(), |_| {}, Some(CALL_TIMEOUT))
            .await
        {
            Ok(response) => {
                self.release(connection);
                Ok(response)
            }
            Err(_) => {
                drop(connection);
                self.invalidate_all();
                if !from_pool {
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                let mut fresh =
                    match IpcConnection::connect_supervised(&self.socket, ClientKind::Web).await {
                        Ok(connection) => connection,
                        Err(_) => {
                            self.invalidate_all();
                            return Err(StatusCode::SERVICE_UNAVAILABLE);
                        }
                    };
                match fresh
                    .request_response(request, |_| {}, Some(CALL_TIMEOUT))
                    .await
                {
                    Ok(response) => {
                        self.release(fresh);
                        Ok(response)
                    }
                    Err(_) => {
                        self.invalidate_all();
                        Err(StatusCode::SERVICE_UNAVAILABLE)
                    }
                }
            }
        }
    }

    pub(crate) async fn call_authority(
        &self,
        request: RemoteRequest,
    ) -> Result<ResponseData, StatusCode> {
        match self.call(Request::RemoteAuthority { request }).await? {
            Response::Ok { data } => Ok(data),
            _ => Err(StatusCode::UNAUTHORIZED),
        }
    }

    pub(crate) async fn authenticate(
        &self,
        client_id: &str,
        secret: &RemoteSecret,
    ) -> Result<Option<String>, StatusCode> {
        let now = Instant::now();
        let key = auth_key(client_id, secret);
        {
            let mut cache = self.lock_auth();
            if let Some(entry) = cache.get(&key) {
                if now < entry.expires_at {
                    return Ok(entry.owner_client_id.clone());
                }
                cache.remove(&key);
            }
        }
        let response = self
            .call(Request::RemoteAuthority {
                request: RemoteRequest::Authenticate {
                    client_id: client_id.to_owned(),
                    mail_secret: secret.clone(),
                },
            })
            .await?;
        match response {
            Response::Ok { data } => {
                let owner = extract_owner(&data);
                self.cache_auth(key, owner.clone(), Instant::now() + self.auth_ttl);
                Ok(owner)
            }
            Response::Error { .. } => {
                self.invalidate_client(client_id, secret);
                Err(StatusCode::UNAUTHORIZED)
            }
        }
    }

    pub(crate) async fn authenticate_owner(
        &self,
        client_id: &str,
        secret: &RemoteSecret,
    ) -> Result<String, StatusCode> {
        self.authenticate(client_id, secret)
            .await?
            .ok_or(StatusCode::UNAUTHORIZED)
    }

    pub(crate) async fn is_authenticated(&self, client_id: &str, secret: &RemoteSecret) -> bool {
        self.authenticate(client_id, secret).await.is_ok()
    }

    pub(crate) async fn touch(
        &self,
        client_id: &str,
        secret: &RemoteSecret,
        session_id: &str,
        surface: &str,
        force: bool,
    ) -> bool {
        let now = Instant::now();
        let hash = secret_hash(secret);
        let key = (
            client_id.to_owned(),
            hash,
            session_id.to_owned(),
            surface.to_owned(),
        );
        if !force {
            let mut cache = self.lock_touch();
            if let Some(&expires_at) = cache.get(&key) {
                if now < expires_at {
                    return true;
                }
                cache.remove(&key);
            }
        }
        match self
            .call(Request::RemoteAuthority {
                request: RemoteRequest::TouchSession {
                    client_id: client_id.to_owned(),
                    mail_secret: secret.clone(),
                    session_id: session_id.to_owned(),
                    surface: surface.to_owned(),
                },
            })
            .await
        {
            Ok(Response::Ok { data }) => {
                let now = Instant::now();
                self.cache_touch(key, now + self.touch_interval);
                if let Some(owner) = extract_owner(&data) {
                    self.cache_auth(
                        (client_id.to_owned(), hash),
                        Some(owner),
                        now + self.auth_ttl,
                    );
                }
                true
            }
            Ok(Response::Error { code, message, .. }) => {
                if code == "remote_host_stopping" || message.contains("Host is stopping") {
                    self.invalidate_all();
                } else {
                    self.invalidate_client(client_id, secret);
                }
                false
            }
            Err(_) => {
                self.invalidate_all();
                false
            }
        }
    }

    pub(crate) async fn close_session(
        &self,
        client_id: &str,
        secret: &RemoteSecret,
        session_id: &str,
    ) {
        let hash = secret_hash(secret);
        self.lock_touch()
            .retain(|k, _| !(k.0 == client_id && k.1 == hash && k.2 == session_id));
        let _ = self
            .call(Request::RemoteAuthority {
                request: RemoteRequest::CloseSession {
                    client_id: client_id.to_owned(),
                    mail_secret: secret.clone(),
                    session_id: session_id.to_owned(),
                },
            })
            .await;
    }

    pub(crate) fn observe_response(
        &self,
        client_id: &str,
        secret: &RemoteSecret,
        response: &Response,
    ) {
        let Response::Error { code, kind, .. } = response else {
            return;
        };
        if code == "remote_host_stopping" {
            self.invalidate_all();
        } else if *kind == IpcErrorKind::Auth || code == "remote_authority_denied" {
            self.invalidate_client(client_id, secret);
        }
    }

    pub(crate) fn observe_client_error(
        &self,
        client_id: &str,
        secret: &RemoteSecret,
        error: &ClientError,
    ) {
        match error {
            ClientError::Daemon { code, .. } if code == "remote_host_stopping" => {
                self.invalidate_all();
            }
            ClientError::Daemon {
                kind: IpcErrorKind::Auth,
                ..
            } => {
                self.invalidate_client(client_id, secret);
            }
            ClientError::Daemon { code, .. } if code == "remote_authority_denied" => {
                self.invalidate_client(client_id, secret);
            }
            ClientError::Closed
            | ClientError::Io(_)
            | ClientError::SelectionChanged
            | ClientError::Connect { .. }
            | ClientError::Transport(_) => {
                self.invalidate_all();
            }
            _ => (),
        }
    }

    pub(crate) fn invalidate_client(&self, client_id: &str, secret: &RemoteSecret) {
        let hash = secret_hash(secret);
        self.lock_auth().remove(&(client_id.to_owned(), hash));
        self.lock_touch()
            .retain(|k, _| !(k.0 == client_id && k.1 == hash));
    }

    pub(crate) fn invalidate_all(&self) {
        self.lock_auth().clear();
        self.lock_touch().clear();
    }

    fn cache_auth(&self, key: AuthKey, owner_client_id: Option<String>, expires_at: Instant) {
        let mut cache = self.lock_auth();
        if cache.len() >= MAX_CACHE_ENTRIES && !cache.contains_key(&key) {
            let now = Instant::now();
            cache.retain(|_, entry| entry.expires_at > now);
            if cache.len() >= MAX_CACHE_ENTRIES {
                cache.clear();
            }
        }
        cache.insert(
            key,
            AuthEntry {
                owner_client_id,
                expires_at,
            },
        );
    }

    fn cache_touch(&self, key: TouchKey, expires_at: Instant) {
        let mut cache = self.lock_touch();
        if cache.len() >= MAX_CACHE_ENTRIES && !cache.contains_key(&key) {
            let now = Instant::now();
            cache.retain(|_, &mut expiry| expiry > now);
            if cache.len() >= MAX_CACHE_ENTRIES {
                cache.clear();
            }
        }
        cache.insert(key, expires_at);
    }
}

fn secret_hash(secret: &RemoteSecret) -> SecretHash {
    sha2::Sha256::digest(secret.expose().as_bytes()).into()
}

fn auth_key(client_id: &str, secret: &RemoteSecret) -> AuthKey {
    (client_id.to_owned(), secret_hash(secret))
}

fn extract_owner(data: &ResponseData) -> Option<String> {
    match data {
        ResponseData::RemoteAuthority {
            response: RemoteResponse::Client { client, .. },
        } => Some(client.client_id.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{SinkExt, StreamExt};
    use mxr_core::{RegisteredClient, RemoteCapability};
    use mxr_protocol::{IpcCodec, IpcMessage, IpcPayload, IPC_PROTOCOL_VERSION};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::net::UnixListener;
    use tokio_util::codec::Framed;

    struct MockAuthorityServer {
        _dir: tempfile::TempDir,
        socket: PathBuf,
        connections: Arc<AtomicUsize>,
        auth_calls: Arc<AtomicUsize>,
        touch_calls: Arc<AtomicUsize>,
        revoked: Arc<AtomicBool>,
        draining: Arc<AtomicBool>,
        drop_next: Arc<AtomicBool>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockAuthorityServer {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn mock_server() -> MockAuthorityServer {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("authority.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let auth_calls = Arc::new(AtomicUsize::new(0));
        let touch_calls = Arc::new(AtomicUsize::new(0));
        let revoked = Arc::new(AtomicBool::new(false));
        let draining = Arc::new(AtomicBool::new(false));
        let drop_next = Arc::new(AtomicBool::new(false));

        let connections_bg = connections.clone();
        let auth_bg = auth_calls.clone();
        let touch_bg = touch_calls.clone();
        let revoked_bg = revoked.clone();
        let draining_bg = draining.clone();
        let drop_bg = drop_next.clone();

        let task = tokio::spawn(async move {
            while let Ok((io, _)) = listener.accept().await {
                connections_bg.fetch_add(1, Ordering::SeqCst);
                let auth_bg = auth_bg.clone();
                let touch_bg = touch_bg.clone();
                let revoked_bg = revoked_bg.clone();
                let draining_bg = draining_bg.clone();
                let drop_bg = drop_bg.clone();
                tokio::spawn(async move {
                    let mut framed = Framed::new(io, IpcCodec::new());
                    while let Some(Ok(frame)) = framed.next().await {
                        let response = match &frame.payload {
                            IpcPayload::Request(Request::DeclareClient { .. }) => Response::Ok {
                                data: ResponseData::Ack,
                            },
                            IpcPayload::Request(Request::GetDaemonIdentity) => Response::Ok {
                                data: ResponseData::DaemonIdentity {
                                    protocol_version: IPC_PROTOCOL_VERSION,
                                    daemon_version: env!("CARGO_PKG_VERSION").into(),
                                    daemon_build_id: mxr_client::current_daemon_build_id(),
                                    daemon_pid: 1,
                                },
                            },
                            IpcPayload::Request(Request::RemoteAuthority { request }) => {
                                if drop_bg.swap(false, Ordering::SeqCst) {
                                    return;
                                }
                                match request {
                                    RemoteRequest::Authenticate { client_id, .. } => {
                                        auth_bg.fetch_add(1, Ordering::SeqCst);
                                        if revoked_bg.load(Ordering::SeqCst) {
                                            Response::Error {
                                                message: "Remote authority denied".into(),
                                                kind: IpcErrorKind::Auth,
                                                code: "remote_authority_denied".into(),
                                                retryable: false,
                                                details: None,
                                            }
                                        } else {
                                            Response::Ok {
                                                data: ResponseData::RemoteAuthority {
                                                    response: RemoteResponse::Client {
                                                        client: client_record(client_id),
                                                        dry_run: false,
                                                    },
                                                },
                                            }
                                        }
                                    }
                                    RemoteRequest::TouchSession { client_id, .. } => {
                                        touch_bg.fetch_add(1, Ordering::SeqCst);
                                        if revoked_bg.load(Ordering::SeqCst) {
                                            Response::Error {
                                                message: "Remote authority denied".into(),
                                                kind: IpcErrorKind::Auth,
                                                code: "remote_authority_denied".into(),
                                                retryable: false,
                                                details: None,
                                            }
                                        } else if draining_bg.load(Ordering::SeqCst) {
                                            Response::Error {
                                                message:
                                                    "Host is stopping; reconnect after it returns"
                                                        .into(),
                                                kind: IpcErrorKind::Auth,
                                                code: "remote_authority_denied".into(),
                                                retryable: false,
                                                details: None,
                                            }
                                        } else {
                                            Response::Ok {
                                                data: ResponseData::RemoteAuthority {
                                                    response: RemoteResponse::Client {
                                                        client: client_record(client_id),
                                                        dry_run: false,
                                                    },
                                                },
                                            }
                                        }
                                    }
                                    _ => Response::Ok {
                                        data: ResponseData::Ack,
                                    },
                                }
                            }
                            other => panic!("unexpected frame {other:?}"),
                        };
                        if framed
                            .send(IpcMessage {
                                expected_workspace: None,
                                id: frame.id,
                                source: ClientKind::Daemon,
                                payload: IpcPayload::Response(response),
                            })
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                });
            }
        });

        MockAuthorityServer {
            _dir: dir,
            socket,
            connections,
            auth_calls,
            touch_calls,
            revoked,
            draining,
            drop_next,
            task,
        }
    }

    fn client_record(client_id: &str) -> RegisteredClient {
        RegisteredClient {
            client_id: client_id
                .strip_prefix("browser:")
                .unwrap_or(client_id)
                .into(),
            name: "test".into(),
            capabilities: vec![RemoteCapability::MailRead],
            created_at: 0,
            expires_at: i64::MAX,
            revoked_at: None,
        }
    }

    #[tokio::test]
    async fn pools_uds_connections_caches_auth_and_throttles_touch() {
        let server = mock_server().await;
        let authority = RemoteAuthority::with_ttls(
            server.socket.clone(),
            Duration::from_secs(5),
            Duration::from_secs(20),
        );
        let secret = RemoteSecret::new("a".repeat(64));

        assert_eq!(
            authority
                .authenticate_owner("native-1", &secret)
                .await
                .unwrap(),
            "native-1"
        );
        assert_eq!(
            authority
                .authenticate_owner("native-1", &secret)
                .await
                .unwrap(),
            "native-1"
        );
        assert_eq!(server.auth_calls.load(Ordering::SeqCst), 1);

        assert!(
            authority
                .touch("native-1", &secret, "sess-1", "cli", false)
                .await
        );
        assert!(
            authority
                .touch("native-1", &secret, "sess-1", "cli", false)
                .await
        );
        assert_eq!(server.touch_calls.load(Ordering::SeqCst), 1);

        assert!(
            authority
                .touch("native-1", &secret, "sess-1", "cli", true)
                .await
        );
        assert_eq!(server.touch_calls.load(Ordering::SeqCst), 2);
        assert_eq!(server.connections.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn evicts_cache_on_revocation_stopping_and_disconnect() {
        let server = mock_server().await;
        let authority = RemoteAuthority::with_ttls(
            server.socket.clone(),
            Duration::from_secs(60),
            Duration::from_secs(60),
        );
        let secret = RemoteSecret::new("b".repeat(64));

        assert!(authority.is_authenticated("native-2", &secret).await);
        assert!(
            authority
                .touch("native-2", &secret, "sess-2", "web", false)
                .await
        );
        assert_eq!(server.auth_calls.load(Ordering::SeqCst), 1);

        authority.observe_response(
            "native-2",
            &secret,
            &Response::Error {
                message: "stopping".into(),
                kind: IpcErrorKind::RateLimited,
                code: "remote_host_stopping".into(),
                retryable: true,
                details: None,
            },
        );
        server.revoked.store(true, Ordering::SeqCst);
        assert!(!authority.is_authenticated("native-2", &secret).await);
        assert_eq!(server.auth_calls.load(Ordering::SeqCst), 2);

        server.revoked.store(false, Ordering::SeqCst);
        assert!(authority.is_authenticated("native-2", &secret).await);
        assert_eq!(server.auth_calls.load(Ordering::SeqCst), 3);

        server.drop_next.store(true, Ordering::SeqCst);
        assert!(
            authority
                .touch("native-2", &secret, "sess-2", "web", true)
                .await
        );
        assert_eq!(server.connections.load(Ordering::SeqCst), 2);

        server.draining.store(true, Ordering::SeqCst);
        assert!(
            !authority
                .touch("native-2", &secret, "sess-2", "web", true)
                .await
        );
        assert!(authority.is_authenticated("native-2", &secret).await);
        assert_eq!(server.auth_calls.load(Ordering::SeqCst), 4);
    }
}

use futures::{SinkExt, StreamExt};
use mxr_core::{
    PendingBrowserApproval, PendingPairing, RegisteredClient, RemoteCapability,
    RemotePasskeyRecord, RemoteSecret,
};
use mxr_protocol::{
    ClientKind, IpcCodec, IpcErrorKind, IpcMessage, IpcPayload, RemoteRequest, RemoteResponse,
    Request as IpcRequest, Response as IpcResponse, ResponseData,
};
use std::sync::{Arc, Mutex};
use tokio::net::{TcpListener, UnixListener};
use tokio_util::codec::Framed;

const ORIGIN: &str = "https://mail.example.test";
const HOST: &str = "mail.example.test";
const OWNER: &str = "0197b000-0000-7000-8000-000000000001";
const MAIL_KEY: &str = "0197b000-0000-7000-8000-000000000002";
const ADMIN_KEY: &str = "0197b000-0000-7000-8000-000000000003";
const FULL_ADMIN_KEY: &str = "0197b000-0000-7000-8000-000000000004";
const MAIL: [RemoteCapability; 4] = [
    RemoteCapability::MailRead,
    RemoteCapability::MailSend,
    RemoteCapability::MailTriage,
    RemoteCapability::MailAi,
];

fn secret() -> String {
    "a".repeat(64)
}

fn cookie(session: &str) -> String {
    format!("__Host-mxr-session=browser:{session}:{}", secret())
}

fn parent(session: &str) -> Option<RegisteredClient> {
    let (client_id, capabilities) = match session {
        OWNER => (format!("host-browser:{OWNER}"), MAIL.to_vec()),
        MAIL_KEY => ("key-mail".to_owned(), MAIL.to_vec()),
        ADMIN_KEY => (
            "key-admin".to_owned(),
            vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
        ),
        FULL_ADMIN_KEY => {
            let mut grants = MAIL.to_vec();
            grants.push(RemoteCapability::RemoteAdmin);
            ("key-full-admin".to_owned(), grants)
        }
        _ => return None,
    };
    Some(RegisteredClient {
        name: format!("{client_id} name"),
        client_id,
        capabilities,
        created_at: 1,
        expires_at: i64::MAX,
        revoked_at: None,
    })
}

fn ok(response: RemoteResponse) -> IpcResponse {
    IpcResponse::Ok {
        data: ResponseData::RemoteAuthority { response },
    }
}

fn approval(request_id: &str) -> PendingBrowserApproval {
    PendingBrowserApproval {
        request_id: request_id.into(),
        code: "K7M9-P2W4".into(),
        device_name: "Safari".into(),
        approved: true,
        created_at: 1,
        expires_at: i64::MAX,
    }
}

fn answer(request: &RemoteRequest, caller: Option<&str>) -> IpcResponse {
    match request {
        RemoteRequest::ListPasskeys => ok(RemoteResponse::Passkeys {
            passkeys: Vec::new(),
            workspace_id: Some("0197b000-0000-7000-8000-0000000000ff".into()),
        }),
        RemoteRequest::ListBrowserApprovals => ok(RemoteResponse::BrowserApprovals {
            approvals: Vec::new(),
        }),
        RemoteRequest::Pairings => ok(RemoteResponse::Pairings {
            pairings: Vec::<PendingPairing>::new(),
        }),
        RemoteRequest::Clients => ok(RemoteResponse::Clients {
            clients: vec![parent(FULL_ADMIN_KEY).unwrap()],
        }),
        RemoteRequest::RevokeClient { client_id, .. }
            if caller.is_some_and(|caller| parent(caller).unwrap().client_id == *client_id) =>
        {
            IpcResponse::Error {
                message: "A device cannot revoke itself here; sign out on that device instead"
                    .into(),
                kind: IpcErrorKind::Policy,
                code: "remote_admin_refused".into(),
                retryable: false,
                details: None,
            }
        }
        RemoteRequest::RevokeClient { client_id, dry_run } => ok(RemoteResponse::Client {
            client: RegisteredClient {
                client_id: client_id.clone(),
                ..parent(MAIL_KEY).unwrap()
            },
            dry_run: *dry_run,
        }),
        RemoteRequest::ApproveBrowserApproval { request_id, .. } => {
            ok(RemoteResponse::BrowserApproval {
                approval: approval(request_id),
            })
        }
        RemoteRequest::ApprovePairing {
            request_id,
            dry_run,
        } => ok(RemoteResponse::Pairing {
            pairing: PendingPairing {
                capabilities: vec![RemoteCapability::MailRead],
                request_id: request_id.clone(),
                name: "Tablet".into(),
                challenge: "challenge".into(),
                expires_at: i64::MAX,
                approved: true,
                failed_attempts: 0,
            },
            dry_run: *dry_run,
        }),
        RemoteRequest::RenamePasskey {
            credential_id,
            name,
        } => ok(RemoteResponse::PasskeyRecord {
            passkey: RemotePasskeyRecord {
                credential_id: credential_id.clone(),
                user_id: "user".into(),
                name: name.clone(),
                aaguid: "aaguid".into(),
                device_type: "multi_device".into(),
                backed_up: true,
                transports: Vec::new(),
                created_at: 1,
                last_used_at: None,
            },
        }),
        RemoteRequest::IssueQrTicket { .. } => ok(RemoteResponse::QrTicket {
            ticket: RemoteSecret::new("d".repeat(64)),
            expires_at: i64::MAX,
        }),
        RemoteRequest::DeletePasskey { .. }
        | RemoteRequest::RejectBrowserApproval { .. }
        | RemoteRequest::RejectPairing { .. } => ok(RemoteResponse::Deleted),
        other => panic!("unexpected authority request {other:?}"),
    }
}

async fn fake_daemon(
    dir: &std::path::Path,
    seen: Arc<Mutex<Vec<String>>>,
) -> (std::path::PathBuf, tokio::task::JoinHandle<()>) {
    let socket = dir.join("access.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let task = tokio::spawn(async move {
        while let Ok((io, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut framed = Framed::new(io, IpcCodec::new());
                while let Some(Ok(frame)) = framed.next().await {
                    let response = match &frame.payload {
                        IpcPayload::Request(IpcRequest::DeclareClient { .. }) => IpcResponse::Ok {
                            data: ResponseData::Ack,
                        },
                        IpcPayload::Request(IpcRequest::GetDaemonIdentity) => IpcResponse::Ok {
                            data: ResponseData::DaemonIdentity {
                                protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
                                daemon_version: env!("CARGO_PKG_VERSION").into(),
                                daemon_build_id: mxr_client::current_daemon_build_id(),
                                daemon_pid: 1,
                            },
                        },
                        IpcPayload::Request(IpcRequest::RemoteAuthority { request }) => {
                            match request {
                                RemoteRequest::Authenticate {
                                    client_id,
                                    mail_secret,
                                }
                                | RemoteRequest::TouchSession {
                                    client_id,
                                    mail_secret,
                                    ..
                                } => match client_id
                                    .strip_prefix("browser:")
                                    .and_then(parent)
                                    .filter(|_| mail_secret.expose() == secret())
                                {
                                    Some(client) => ok(RemoteResponse::Client {
                                        client,
                                        dry_run: false,
                                    }),
                                    None => IpcResponse::Error {
                                        message: "Remote authority denied".into(),
                                        kind: IpcErrorKind::Auth,
                                        code: "remote_authority_denied".into(),
                                        retryable: false,
                                        details: None,
                                    },
                                },
                                other => {
                                    seen.lock().unwrap().push(format!("host:{other:?}"));
                                    answer(other, None)
                                }
                            }
                        }
                        IpcPayload::Request(IpcRequest::RemoteRead {
                            client_id,
                            mail_secret,
                            request,
                            ..
                        }) => {
                            assert_eq!(mail_secret.expose(), secret());
                            let IpcRequest::RemoteAuthority { request } = &**request else {
                                panic!("unexpected remote read {request:?}");
                            };
                            seen.lock()
                                .unwrap()
                                .push(format!("scoped:{client_id}:{request:?}"));
                            answer(request, client_id.strip_prefix("browser:"))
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
    (socket, task)
}

struct Gateway {
    base: String,
    http: reqwest::Client,
    seen: Arc<Mutex<Vec<String>>>,
    tasks: [tokio::task::JoinHandle<()>; 2],
    _dir: tempfile::TempDir,
}

impl Gateway {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (socket, ipc) = fake_daemon(dir.path(), seen.clone()).await;
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = tcp.local_addr().unwrap();
        let app = crate::remote_browser::router(socket, ORIGIN).unwrap();
        let http = tokio::spawn(async move {
            axum::serve(tcp, app).await.unwrap();
        });
        Self {
            base: format!("http://{addr}/api/v1/remote/access"),
            http: reqwest::Client::new(),
            seen,
            tasks: [http, ipc],
            _dir: dir,
        }
    }

    async fn send(
        &self,
        session: &str,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> (reqwest::StatusCode, serde_json::Value) {
        self.send_declared(session, None, method, path, body).await
    }

    async fn send_declared(
        &self,
        session: &str,
        protocol: Option<&str>,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> (reqwest::StatusCode, serde_json::Value) {
        let mut request = self
            .http
            .request(method, format!("{}/{path}", self.base))
            .header("host", HOST)
            .header("origin", ORIGIN)
            .header("cookie", cookie(session));
        if let Some(protocol) = protocol {
            request = request.header(mxr_protocol::PEER_PROTOCOL_HEADER, protocol);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        (status, response.json().await.unwrap_or_default())
    }

    fn take_seen(&self) -> Vec<String> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.tasks.iter().for_each(tokio::task::JoinHandle::abort);
    }
}

fn writes() -> Vec<(reqwest::Method, &'static str, Option<serde_json::Value>)> {
    let credential = serde_json::json!({
        "id": "AQ",
        "rawId": "AQ",
        "response": {"attestationObject": "AQ", "clientDataJSON": "AQ"},
        "type": "public-key",
        "extensions": {}
    });
    vec![
        (
            reqwest::Method::POST,
            "passkeys/start",
            Some(serde_json::json!({})),
        ),
        (
            reqwest::Method::POST,
            "passkeys/finish",
            Some(serde_json::json!({"ceremony_id": "missing", "credential": credential})),
        ),
        (
            reqwest::Method::PUT,
            "passkeys/cred-1",
            Some(serde_json::json!({"name": "Laptop"})),
        ),
        (reqwest::Method::DELETE, "passkeys/cred-1", None),
        (reqwest::Method::POST, "qr", Some(serde_json::json!({}))),
        (
            reqwest::Method::POST,
            "browser-approvals/req-1/approve",
            Some(serde_json::json!({})),
        ),
        (
            reqwest::Method::POST,
            "browser-approvals/req-1/reject",
            Some(serde_json::json!({})),
        ),
        (
            reqwest::Method::POST,
            "pairings/pairing-1/approve",
            Some(serde_json::json!({})),
        ),
        (
            reqwest::Method::POST,
            "pairings/pairing-1/reject",
            Some(serde_json::json!({})),
        ),
        (
            reqwest::Method::POST,
            "clients/key-other/revoke",
            Some(serde_json::json!({})),
        ),
    ]
}

#[tokio::test]
async fn a_full_mail_key_without_remote_admin_cannot_manage_access_from_its_browser() {
    let gateway = Gateway::start().await;
    let (status, body) = gateway
        .send(MAIL_KEY, reqwest::Method::GET, "overview", None)
        .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "remote_grant_required");
    assert!(body["message"]
        .as_str()
        .unwrap()
        .contains("mxr serve clients grant key-mail --allow-admin --confirm"));
    for (method, path, payload) in writes() {
        let (status, body) = gateway.send(MAIL_KEY, method, path, payload).await;
        assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{path}: {body}");
        assert_eq!(body["error"], "remote_grant_required", "{path}");
    }
    assert!(gateway.take_seen().is_empty());
}

#[tokio::test]
async fn an_admin_key_browser_is_limited_like_the_device_admin_api() {
    let gateway = Gateway::start().await;
    let (status, body) = gateway
        .send(ADMIN_KEY, reqwest::Method::GET, "overview", None)
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let scoped = format!("scoped:browser:{ADMIN_KEY}:");
    let seen = gateway.take_seen();
    assert_eq!(seen.len(), 4, "{seen:?}");
    assert!(
        seen.iter().all(|item| item.starts_with(&scoped)),
        "{seen:?}"
    );

    for (method, path, payload) in writes() {
        let enrolls = path.starts_with("passkeys/start")
            || path.starts_with("passkeys/finish")
            || path == "qr"
            || method == reqwest::Method::PUT;
        let (status, body) = gateway.send(ADMIN_KEY, method, path, payload).await;
        if enrolls {
            assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{path}: {body}");
            assert_eq!(body["error"], "insufficient_capabilities", "{path}");
        } else {
            assert_eq!(status, reqwest::StatusCode::OK, "{path}: {body}");
        }
    }
    let seen = gateway.take_seen();
    assert_eq!(seen.len(), 6, "{seen:?}");
    assert!(
        seen.iter().all(|item| item.starts_with(&scoped)),
        "{seen:?}"
    );

    let (status, body) = gateway
        .send(
            ADMIN_KEY,
            reqwest::Method::POST,
            "clients/key-admin/revoke",
            Some(serde_json::json!({})),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "remote_admin_refused");
    assert!(body["message"]
        .as_str()
        .unwrap()
        .contains("cannot revoke itself"));
}

#[tokio::test]
async fn an_admin_key_with_every_mail_grant_can_enroll_sign_ins_on_the_host() {
    let gateway = Gateway::start().await;
    let (status, body) = gateway
        .send(
            FULL_ADMIN_KEY,
            reqwest::Method::POST,
            "qr",
            Some(serde_json::json!({})),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body["url"].as_str().unwrap().contains("#mxr-ticket="));
    assert_eq!(
        gateway.take_seen(),
        vec!["host:IssueQrTicket { created_by: \"key-full-admin name\" }".to_owned()]
    );
}

#[tokio::test]
async fn a_passkey_owner_session_still_manages_access_on_the_host() {
    let gateway = Gateway::start().await;
    let (status, body) = gateway
        .send(OWNER, reqwest::Method::GET, "overview", None)
        .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    for (method, path, payload) in writes() {
        if path.starts_with("passkeys/finish") {
            continue;
        }
        let (status, body) = gateway.send(OWNER, method, path, payload).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{path}: {body}");
    }
    let seen = gateway.take_seen();
    assert!(
        seen.iter().all(|item| item.starts_with("host:")),
        "{seen:?}"
    );
    assert!(seen
        .iter()
        .any(|item| item.starts_with("host:ApproveBrowserApproval")));
    assert!(seen
        .iter()
        .any(|item| item.starts_with("host:RevokeClient")));
}

#[tokio::test]
async fn the_access_overview_hides_the_admin_grant_from_pages_that_cannot_decode_it() {
    let gateway = Gateway::start().await;
    for session in [OWNER, ADMIN_KEY] {
        for (protocol, has_admin) in [(None, false), (Some("38"), false), (Some("39"), true)] {
            let (status, body) = gateway
                .send_declared(session, protocol, reqwest::Method::GET, "overview", None)
                .await;
            assert_eq!(status, reqwest::StatusCode::OK, "{body}");
            let capabilities = body["clients"][0]["capabilities"].as_array().unwrap();
            assert_eq!(
                capabilities.contains(&serde_json::json!("remote_admin")),
                has_admin,
                "{session} {protocol:?}: {body}"
            );
            assert!(capabilities.contains(&serde_json::json!("mail_read")));
        }
    }
}

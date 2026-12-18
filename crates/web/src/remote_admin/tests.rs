use futures::{SinkExt, StreamExt};
use mxr_core::{
    PendingPairing, RegisteredClient, RemoteCapability, RemotePasskeyRecord, RemotePasskeyStored,
    RemoteSecret,
};
use mxr_protocol::{
    ClientKind, IpcCodec, IpcErrorKind, IpcMessage, IpcPayload, RemoteRequest, RemoteResponse,
    Request as IpcRequest, Response as IpcResponse, ResponseData,
};
use std::sync::{Arc, Mutex};
use tokio::net::{TcpListener, UnixListener};
use tokio_util::codec::Framed;

const ADMIN: &str = "0197a000-0000-7000-8000-00000000000a";
const READER: &str = "0197a000-0000-7000-8000-00000000000b";
const KEY: &str = "0197a000-0000-7000-8000-00000000000c";

fn client(id: &str, capabilities: Vec<RemoteCapability>) -> RegisteredClient {
    RegisteredClient {
        capabilities,
        client_id: id.into(),
        name: format!("client {id}"),
        created_at: 1,
        expires_at: i64::MAX,
        revoked_at: None,
    }
}

fn ok(response: RemoteResponse) -> IpcResponse {
    IpcResponse::Ok {
        data: ResponseData::RemoteAuthority { response },
    }
}

fn admin_answer(request: &RemoteRequest) -> IpcResponse {
    match request {
        RemoteRequest::Clients => ok(RemoteResponse::Clients {
            clients: vec![
                client(
                    ADMIN,
                    vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
                ),
                client(KEY, vec![RemoteCapability::MailRead]),
            ],
        }),
        RemoteRequest::AccessKeys => ok(RemoteResponse::Clients {
            clients: vec![client(KEY, vec![RemoteCapability::MailRead])],
        }),
        RemoteRequest::Pairings => ok(RemoteResponse::Pairings {
            pairings: vec![PendingPairing {
                capabilities: vec![RemoteCapability::MailRead],
                request_id: "pairing-1".into(),
                name: "Tablet".into(),
                challenge: "challenge".into(),
                expires_at: i64::MAX,
                approved: false,
                failed_attempts: 0,
            }],
        }),
        RemoteRequest::ListBrowserApprovals => ok(RemoteResponse::BrowserApprovals {
            approvals: Vec::new(),
        }),
        RemoteRequest::ListPasskeys => ok(RemoteResponse::Passkeys {
            passkeys: vec![RemotePasskeyStored {
                record: RemotePasskeyRecord {
                    credential_id: "cred-1".into(),
                    user_id: "user".into(),
                    name: "Laptop".into(),
                    aaguid: "aaguid".into(),
                    device_type: "multi_device".into(),
                    backed_up: true,
                    transports: Vec::new(),
                    created_at: 1,
                    last_used_at: None,
                },
                passkey_json: "{\"cred\":\"private-shape\"}".into(),
            }],
            workspace_id: None,
        }),
        RemoteRequest::CreateAccessKey { capabilities, .. }
            if capabilities.contains(&RemoteCapability::RemoteAdmin) =>
        {
            IpcResponse::Error {
                message: "Only the computer that runs mxr can grant device management".into(),
                kind: IpcErrorKind::Policy,
                code: "remote_admin_refused".into(),
                retryable: false,
                details: None,
            }
        }
        RemoteRequest::CreateAccessKey { name, capabilities } => ok(RemoteResponse::AccessKey {
            client: RegisteredClient {
                name: name.clone(),
                ..client(KEY, capabilities.clone())
            },
            access_key: RemoteSecret::new(format!("{KEY}:{}", "f".repeat(64))),
        }),
        RemoteRequest::RevokeClient { client_id, dry_run } => ok(RemoteResponse::Client {
            client: client(client_id, vec![RemoteCapability::MailRead]),
            dry_run: *dry_run,
        }),
        RemoteRequest::ApprovePairing {
            request_id,
            dry_run,
        } => ok(RemoteResponse::Pairing {
            pairing: PendingPairing {
                capabilities: vec![RemoteCapability::MailRead, RemoteCapability::RemoteAdmin],
                request_id: request_id.clone(),
                name: "Tablet".into(),
                challenge: "challenge".into(),
                expires_at: i64::MAX,
                approved: !dry_run,
                failed_attempts: 0,
            },
            dry_run: *dry_run,
        }),
        RemoteRequest::DeletePasskey { .. } | RemoteRequest::RejectPairing { .. } => {
            ok(RemoteResponse::Deleted)
        }
        other => panic!("unexpected admin request {other:?}"),
    }
}

async fn fake_daemon(
    dir: &std::path::Path,
    seen: Arc<Mutex<Vec<String>>>,
) -> (std::path::PathBuf, tokio::task::JoinHandle<()>) {
    let socket = dir.join("admin.sock");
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
                                RemoteRequest::Authenticate { client_id, .. }
                                | RemoteRequest::TouchSession { client_id, .. }
                                    if client_id == ADMIN || client_id == READER =>
                                {
                                    ok(RemoteResponse::Client {
                                        client: client(client_id, vec![RemoteCapability::MailRead]),
                                        dry_run: false,
                                    })
                                }
                                RemoteRequest::Authenticate { .. }
                                | RemoteRequest::TouchSession { .. } => IpcResponse::Error {
                                    message: "Remote authority denied".into(),
                                    kind: IpcErrorKind::Auth,
                                    code: "remote_authority_denied".into(),
                                    retryable: false,
                                    details: None,
                                },
                                other => panic!("admin request {other:?} must never reach the host unauthenticated"),
                            }
                        }
                        IpcPayload::Request(IpcRequest::RemoteRead {
                            client_id,
                            mail_secret,
                            request,
                            ..
                        }) => {
                            assert_eq!(mail_secret.expose(), "a".repeat(64));
                            if matches!(&**request, IpcRequest::GetRemoteReady) {
                                let response = IpcResponse::Ok {
                                    data: ResponseData::RemoteReady {
                                        protocol_version: mxr_protocol::IPC_PROTOCOL_VERSION,
                                        min_protocol_version: Some(
                                            mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                                        ),
                                        host_id: "host".into(),
                                        workspace: mxr_protocol::ArchiveWorkspaceData {
                                            workspace_id: "ws".into(),
                                            recovery_generation: "gen".into(),
                                        },
                                        client_id: client_id.clone(),
                                        capabilities: vec![
                                            RemoteCapability::MailRead,
                                            RemoteCapability::RemoteAdmin,
                                        ],
                                        accepting_mail: true,
                                        shutdown_deadline_at: None,
                                        boot_id: "boot".into(),
                                        attachment_transfer_supported: true,
                                        draft_attachment_upload_supported: true,
                                        draft_revision_supported: true,
                                        send_outcome_supported: true,
                                    },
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
                                continue;
                            }
                            let IpcRequest::RemoteAuthority { request } = &**request else {
                                panic!("unexpected remote read {request:?}");
                            };
                            seen.lock()
                                .unwrap()
                                .push(format!("{client_id}:{request:?}"));
                            if client_id == READER {
                                IpcResponse::Error {
                                    message: "Remote operation `remote_authority` needs a host-approved grant this connection lacks".into(),
                                    kind: IpcErrorKind::Auth,
                                    code: "remote_grant_required".into(),
                                    retryable: false,
                                    details: Some(serde_json::json!({
                                        "missing_capabilities": ["remote_admin"],
                                        "grant_command": format!("mxr serve clients grant {READER} --allow-admin --confirm"),
                                    })),
                                }
                            } else {
                                admin_answer(request)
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
    (socket, task)
}

#[tokio::test]
async fn device_management_runs_only_as_the_authenticated_device_and_maps_refusals_to_403() {
    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (socket, ipc) = fake_daemon(dir.path(), seen.clone()).await;
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = tcp.local_addr().unwrap();
    let http = tokio::spawn(async move {
        axum::serve(tcp, crate::remote_gateway::router(socket))
            .await
            .unwrap();
    });
    let http_client = reqwest::Client::new();
    let base = format!("http://{addr}/api/v1/remote/admin");
    let secret = "a".repeat(64);
    let admin = format!("Bearer {ADMIN}:{secret}");
    let reader = format!("Bearer {READER}:{secret}");

    let anonymous = http_client
        .get(format!("{base}/overview"))
        .header("authorization", format!("Bearer {KEY}:{}", "b".repeat(64)))
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), reqwest::StatusCode::UNAUTHORIZED);
    let cross_site = http_client
        .get(format!("{base}/overview"))
        .header("authorization", &admin)
        .header("origin", "https://attacker.example")
        .send()
        .await
        .unwrap();
    assert_eq!(cross_site.status(), reqwest::StatusCode::FORBIDDEN);

    let denied = http_client
        .get(format!("{base}/overview"))
        .header("authorization", &reader)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), reqwest::StatusCode::FORBIDDEN);
    let body: serde_json::Value = denied.json().await.unwrap();
    assert_eq!(body["code"], "remote_grant_required");
    assert_eq!(
        body["details"]["missing_capabilities"],
        serde_json::json!(["remote_admin"])
    );
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("host-approved grant"));

    let overview = http_client
        .get(format!("{base}/overview"))
        .header("authorization", &admin)
        .send()
        .await
        .unwrap();
    assert_eq!(overview.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = overview.json().await.unwrap();
    assert_eq!(body["self_client_id"], ADMIN);
    assert_eq!(body["devices"].as_array().unwrap().len(), 1);
    assert_eq!(body["devices"][0]["client_id"], ADMIN);
    assert_eq!(body["access_keys"][0]["client_id"], KEY);
    assert_eq!(body["pairings"][0]["request_id"], "pairing-1");
    assert_eq!(body["passkeys"][0]["credential_id"], "cred-1");
    assert!(!body.to_string().contains("private-shape"));

    let created = http_client
        .post(format!("{base}/keys"))
        .header("authorization", &admin)
        .json(&serde_json::json!({"name": "Tablet", "capabilities": ["mail_read"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = created.json().await.unwrap();
    assert_eq!(body["access_key"], format!("{KEY}:{}", "f".repeat(64)));
    assert_eq!(body["client"]["name"], "Tablet");

    let escalation = http_client
        .post(format!("{base}/keys"))
        .header("authorization", &admin)
        .json(&serde_json::json!({"name": "Admin", "capabilities": ["mail_read", "remote_admin"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(escalation.status(), reqwest::StatusCode::FORBIDDEN);
    let body: serde_json::Value = escalation.json().await.unwrap();
    assert_eq!(body["code"], "remote_admin_refused");

    let unknown_field = http_client
        .post(format!("{base}/keys"))
        .header("authorization", &admin)
        .json(&serde_json::json!({"name": "Admin", "capabilities": ["mail_read"], "client_id": ADMIN}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        unknown_field.status(),
        reqwest::StatusCode::UNPROCESSABLE_ENTITY
    );

    let missing_preview = http_client
        .post(format!("{base}/clients/{KEY}/revoke"))
        .header("authorization", &admin)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        missing_preview.status(),
        reqwest::StatusCode::UNPROCESSABLE_ENTITY
    );
    let preview = http_client
        .post(format!("{base}/clients/{KEY}/revoke"))
        .header("authorization", &admin)
        .json(&serde_json::json!({"dry_run": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(preview.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = preview.json().await.unwrap();
    assert_eq!(body["dry_run"], true);

    for (method, path) in [
        (reqwest::Method::DELETE, "passkeys/cred-1"),
        (reqwest::Method::POST, "pairings/pairing-1/reject"),
    ] {
        let response = http_client
            .request(method, format!("{base}/{path}"))
            .header("authorization", &admin)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK, "{path}");
    }

    let recorded = seen.lock().unwrap().clone();
    assert!(recorded
        .iter()
        .all(|item| item.starts_with(ADMIN) || item.starts_with(READER)));
    assert!(recorded
        .iter()
        .any(|item| item.starts_with(&format!("{ADMIN}:CreateAccessKey"))));
    http.abort();
    ipc.abort();
}

#[tokio::test]
async fn device_lists_readiness_and_approvals_hide_the_admin_grant_from_clients_that_cannot_decode_it(
) {
    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (socket, ipc) = fake_daemon(dir.path(), seen).await;
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = tcp.local_addr().unwrap();
    let http = tokio::spawn(async move {
        axum::serve(tcp, crate::remote_gateway::router(socket))
            .await
            .unwrap();
    });
    let http_client = reqwest::Client::new();
    let base = format!("http://{addr}/api/v1/remote");
    let admin = format!("Bearer {ADMIN}:{}", "a".repeat(64));
    let both = serde_json::json!(["mail_read", "remote_admin"]);
    let read_only = serde_json::json!(["mail_read"]);

    for (header, expected) in [
        (None, &read_only),
        (Some("38"), &read_only),
        (Some("39"), &both),
    ] {
        let send = |request: reqwest::RequestBuilder| {
            let request = request.header("authorization", &admin);
            match header {
                Some(value) => request.header(mxr_protocol::PEER_PROTOCOL_HEADER, value),
                None => request,
            }
        };
        let overview: serde_json::Value = send(http_client.get(format!("{base}/admin/overview")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            &overview["devices"][0]["capabilities"], expected,
            "overview {header:?}"
        );

        let approved: serde_json::Value = send(
            http_client
                .post(format!("{base}/admin/pairings/pairing-1/approve"))
                .json(&serde_json::json!({"dry_run": true})),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        assert_eq!(
            &approved["pairing"]["capabilities"], expected,
            "approve {header:?}"
        );

        let ready: serde_json::Value = send(http_client.get(format!("{base}/ready")))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(&ready["capabilities"], expected, "ready {header:?}");
    }
    http.abort();
    ipc.abort();
}

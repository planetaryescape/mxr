use super::*;
use futures::{SinkExt, StreamExt};
use mxr_core::{RegisteredClient, RemoteCapability};
use mxr_protocol::{
    ArchiveWorkspaceData, IpcCodec, IpcErrorKind, IpcMessage, IpcPayload, Response as IpcResponse,
    IPC_PROTOCOL_VERSION,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};
use tokio::net::{TcpListener, UnixListener};
use tokio_util::codec::Framed;

async fn gateway() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = router(
        std::path::PathBuf::from("/missing-browser-test.sock"),
        "https://mail.example.test",
    )
    .unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{address}"), task)
}

#[tokio::test]
async fn browser_has_no_loopback_bootstrap_or_cross_origin_mutation_path() {
    let (base, task) = gateway().await;
    let client = reqwest::Client::new();
    let root = client
        .get(format!("{base}/"))
        .header("host", "mail.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(root.headers().get("x-frame-options").unwrap(), "DENY");
    assert_eq!(
        root.headers().get("referrer-policy").unwrap(),
        "same-origin"
    );
    assert!(root.text().await.unwrap().contains("single-use code"));
    let launch = client
        .get(format!("{base}/api/v1/remote/browser-launch"))
        .header("host", "mail.example.test")
        .header(
            "cookie",
            format!(
                "{COOKIE}=browser:{}:{}",
                uuid::Uuid::now_v7(),
                "a".repeat(64)
            ),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(launch.status(), reqwest::StatusCode::OK);
    assert!(launch.text().await.unwrap().contains("single-use code"));
    let code = "a".repeat(64);
    let with_code = client
        .get(format!("{base}/api/v1/remote/browser-launch?code={code}"))
        .header("host", "mail.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(with_code.status(), reqwest::StatusCode::OK);
    assert!(with_code.headers().get("set-cookie").is_none());
    let body = with_code.text().await.unwrap();
    assert!(!body.contains(&code));
    assert!(!body.contains("value=\""));
    let bootstrap = client
        .get(format!("{base}/api/v1/auth/local-token"))
        .header("host", "mail.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(bootstrap.status(), reqwest::StatusCode::UNAUTHORIZED);
    for origin in [None, Some("null"), Some("https://evil.test")] {
        let mut request = client
            .post(format!("{base}/api/v1/remote/browser-session"))
            .header("host", "mail.example.test")
            .form(&[("code", "a".repeat(64))]);
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        assert_eq!(
            request.send().await.unwrap().status(),
            reqwest::StatusCode::FORBIDDEN
        );
    }
    let spoof = client
        .get(format!("{base}/"))
        .header("host", "evil.test")
        .header("x-forwarded-host", "mail.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(spoof.status(), reqwest::StatusCode::FORBIDDEN);
    task.abort();
}

#[test]
fn duplicate_or_malformed_cookies_cannot_select_another_principal() {
    let authority = RemoteAuthority::new(std::path::PathBuf::from("/missing.sock"));
    let secret = "a".repeat(64);
    let id = uuid::Uuid::now_v7();
    let valid = format!("{COOKIE}=browser:{id}:{secret}");
    let request = Request::builder()
        .header(header::COOKIE, &valid)
        .body(axum::body::Body::empty())
        .unwrap();
    assert!(cookie(&request, &authority).is_some());
    let duplicate = Request::builder()
        .header(header::COOKIE, format!("{valid}; {valid}"))
        .body(axum::body::Body::empty())
        .unwrap();
    assert!(cookie(&duplicate, &authority).is_none());
    let malformed = Request::builder()
        .header(header::COOKIE, format!("{COOKIE}=native:{id}:{secret}"))
        .body(axum::body::Body::empty())
        .unwrap();
    assert!(cookie(&malformed, &authority).is_none());
}

#[test]
fn bearer_parser_accepts_paired_native_and_rejects_browser_session_id() {
    let authority = RemoteAuthority::new(std::path::PathBuf::from("/missing.sock"));
    let secret = "b".repeat(64);
    let valid = Request::builder()
        .header(header::AUTHORIZATION, format!("Bearer client-1:{secret}"))
        .body(axum::body::Body::empty())
        .unwrap();
    assert!(bearer_proof(&valid, &authority).is_some());

    let browser_id = Request::builder()
        .header(
            header::AUTHORIZATION,
            format!("Bearer browser:{}:{secret}", uuid::Uuid::now_v7()),
        )
        .body(axum::body::Body::empty())
        .unwrap();
    assert!(bearer_proof(&browser_id, &authority).is_none());

    let short = Request::builder()
        .header(header::AUTHORIZATION, "Bearer client-1:abcd")
        .body(axum::body::Body::empty())
        .unwrap();
    assert!(bearer_proof(&short, &authority).is_none());
}

#[tokio::test]
async fn native_bearer_authenticates_api_requests_and_keeps_host_routes_blocked() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("bearer-gateway.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let remote_reads = Arc::new(Mutex::new(Vec::<String>::new()));
    let auth_calls = Arc::new(AtomicUsize::new(0));
    let reads_bg = remote_reads.clone();
    let auth_bg = auth_calls.clone();
    let secret = "c".repeat(64);
    let expected_secret = secret.clone();

    let ipc = tokio::spawn(async move {
        while let Ok((io, _)) = listener.accept().await {
            let reads_bg = reads_bg.clone();
            let auth_bg = auth_bg.clone();
            let expected_secret = expected_secret.clone();
            tokio::spawn(async move {
                let mut framed = Framed::new(io, IpcCodec::new());
                while let Some(Ok(frame)) = framed.next().await {
                    let response = match &frame.payload {
                        IpcPayload::Request(IpcRequest::DeclareClient { .. }) => IpcResponse::Ok {
                            data: ResponseData::Ack,
                        },
                        IpcPayload::Request(IpcRequest::GetDaemonIdentity) => IpcResponse::Ok {
                            data: ResponseData::DaemonIdentity {
                                protocol_version: IPC_PROTOCOL_VERSION,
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
                                } => {
                                    auth_bg.fetch_add(1, Ordering::SeqCst);
                                    if client_id == "raycast-client"
                                        && mail_secret.expose() == expected_secret
                                    {
                                        IpcResponse::Ok {
                                            data: ResponseData::RemoteAuthority {
                                                response: RemoteResponse::Client {
                                                    client: RegisteredClient {
                                                        client_id: "raycast-client".into(),
                                                        name: "Raycast".into(),
                                                        capabilities: vec![
                                                            RemoteCapability::MailRead,
                                                            RemoteCapability::MailTriage,
                                                        ],
                                                        created_at: 0,
                                                        expires_at: i64::MAX,
                                                        revoked_at: None,
                                                    },
                                                    dry_run: false,
                                                },
                                            },
                                        }
                                    } else {
                                        IpcResponse::Error {
                                            message: "Remote authority denied".into(),
                                            kind: IpcErrorKind::Auth,
                                            code: "remote_authority_denied".into(),
                                            retryable: false,
                                            details: None,
                                        }
                                    }
                                }
                                RemoteRequest::TouchSession {
                                    client_id,
                                    mail_secret,
                                    surface,
                                    ..
                                } => {
                                    assert_eq!(client_id, "raycast-client");
                                    assert_eq!(mail_secret.expose(), expected_secret);
                                    assert_eq!(surface, "desktop");
                                    IpcResponse::Ok {
                                        data: ResponseData::RemoteAuthority {
                                            response: RemoteResponse::Client {
                                                client: RegisteredClient {
                                                    client_id: "raycast-client".into(),
                                                    name: "Raycast".into(),
                                                    capabilities: vec![
                                                        RemoteCapability::MailRead,
                                                        RemoteCapability::MailTriage,
                                                    ],
                                                    created_at: 0,
                                                    expires_at: i64::MAX,
                                                    revoked_at: None,
                                                },
                                                dry_run: false,
                                            },
                                        },
                                    }
                                }
                                _ => IpcResponse::Ok {
                                    data: ResponseData::Ack,
                                },
                            }
                        }
                        IpcPayload::Request(IpcRequest::RemoteRead {
                            client_id,
                            mail_secret,
                            request,
                            ..
                        }) => {
                            assert_eq!(client_id, "raycast-client");
                            assert_eq!(mail_secret.expose(), expected_secret);
                            let data = match &**request {
                                IpcRequest::GetArchiveWorkspace => {
                                    reads_bg.lock().unwrap().push("GetArchiveWorkspace".into());
                                    ResponseData::ArchiveWorkspace {
                                        workspace: ArchiveWorkspaceData {
                                            workspace_id: "ws-1".into(),
                                            recovery_generation: "gen-1".into(),
                                        },
                                    }
                                }
                                IpcRequest::GetRemoteReady => {
                                    reads_bg.lock().unwrap().push("GetRemoteReady".into());
                                    ResponseData::RemoteReady {
                                        accepting_mail: true,
                                        boot_id: "boot-1".into(),
                                        shutdown_deadline_at: None,
                                        protocol_version: IPC_PROTOCOL_VERSION,
                                        min_protocol_version: Some(
                                            mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                                        ),
                                        host_id: "host-1".into(),
                                        workspace: ArchiveWorkspaceData {
                                            workspace_id: "ws-1".into(),
                                            recovery_generation: "gen-1".into(),
                                        },
                                        client_id: client_id.clone(),
                                        capabilities: vec![
                                            RemoteCapability::MailRead,
                                            RemoteCapability::MailTriage,
                                        ],
                                        attachment_transfer_supported: true,
                                        draft_attachment_upload_supported: true,
                                        draft_revision_supported: true,
                                        send_outcome_supported: true,
                                    }
                                }
                                IpcRequest::ListAccounts => {
                                    ResponseData::Accounts { accounts: vec![] }
                                }
                                IpcRequest::Count { .. } => ResponseData::Count { count: 0 },
                                IpcRequest::Ping => {
                                    reads_bg.lock().unwrap().push("Ping".into());
                                    ResponseData::Pong
                                }
                                IpcRequest::SyncAll => {
                                    reads_bg.lock().unwrap().push("SyncAll".into());
                                    ResponseData::SyncBatch { results: vec![] }
                                }
                                IpcRequest::ReadInlineImage { offset: 0, .. } => {
                                    reads_bg.lock().unwrap().push("ReadInlineImage".into());
                                    ResponseData::InlineImageChunk {
                                        chunk: mxr_protocol::InlineImageChunkData {
                                            mime_type: "image/png".into(),
                                            total_length: 4,
                                            offset: 0,
                                            data_base64: "iVBORw==".into(),
                                        },
                                    }
                                }
                                IpcRequest::GetEventChanges { .. } => {
                                    reads_bg.lock().unwrap().push("GetEventChanges".into());
                                    ResponseData::EventChanges {
                                        cursor: "boot-1:1".into(),
                                        boot_id: "boot-1".into(),
                                        events: vec![mxr_protocol::SequencedDaemonEvent {
                                            seq: 1,
                                            cursor: "boot-1:1".into(),
                                            event: mxr_protocol::DaemonEvent::SyncError {
                                                account_id: mxr_core::AccountId::new(),
                                                error: "host-secret-detail".into(),
                                            },
                                        }],
                                        reset_required: false,
                                        has_more: false,
                                    }
                                }
                                other => panic!("unexpected remote read {other:?}"),
                            };
                            IpcResponse::Ok { data }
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

    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let app = router(socket, "https://mail.example.test").unwrap();
    let http = tokio::spawn(async move {
        axum::serve(tcp, app).await.unwrap();
    });
    let base = format!("http://{address}");
    let client = reqwest::Client::new();
    let bearer = format!("Bearer raycast-client:{secret}");

    let ping = client
        .post(format!("{base}/api/v1/admin/ping"))
        .header("host", "mail.example.test")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(ping.status(), reqwest::StatusCode::OK);
    assert_eq!(ping.headers()["cache-control"], "no-store");
    let ping_json: serde_json::Value = ping.json().await.unwrap();
    assert_eq!(ping_json["pong"], true);

    let msg_id = mxr_core::MessageId::new();
    let image_url = format!("{base}/api/v1/mail/messages/{msg_id}/inline-image?source=cid:logo");
    let image = client
        .get(&image_url)
        .header("host", "mail.example.test")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(image.status(), reqwest::StatusCode::OK);
    assert_eq!(
        image.headers()["cache-control"],
        "private, max-age=86400, immutable"
    );
    assert_eq!(image.headers()["vary"], "Cookie, Authorization");
    let image_etag = image.headers()["etag"].to_str().unwrap().to_owned();

    let image_cached = client
        .get(&image_url)
        .header("host", "mail.example.test")
        .header("authorization", &bearer)
        .header("if-none-match", &image_etag)
        .send()
        .await
        .unwrap();
    assert_eq!(image_cached.status(), reqwest::StatusCode::NOT_MODIFIED);
    assert_eq!(image_cached.headers()["etag"], image_etag.as_str());
    assert_eq!(
        image_cached.headers()["cache-control"],
        "private, max-age=86400, immutable"
    );

    let post_no_origin = client
        .post(format!("{base}/api/v1/mail/sync/all"))
        .header("host", "mail.example.test")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(post_no_origin.status(), reqwest::StatusCode::OK);

    let changes = client
        .get(format!("{base}/api/v1/changes?since=boot-1:0"))
        .header("host", "mail.example.test")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(changes.status(), reqwest::StatusCode::OK);
    let changes_body: serde_json::Value = changes.json().await.unwrap();
    assert_eq!(changes_body["cursor"], "boot-1:1");
    assert_eq!(
        changes_body["events"][0]["event"]["error"],
        "Remote operation failed; inspect host diagnostics"
    );

    let mut sse = client
        .get(format!("{base}/api/v1/events/stream"))
        .header("host", "mail.example.test")
        .header("authorization", &bearer)
        .header("last-event-id", "boot-1:0")
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), reqwest::StatusCode::OK);
    assert_eq!(sse.headers()["content-type"], "text/event-stream");
    assert_eq!(sse.headers()["cache-control"], "no-cache, no-store");
    let sse_chunk = tokio::time::timeout(std::time::Duration::from_secs(2), sse.chunk())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let sse_text = String::from_utf8_lossy(&sse_chunk);
    assert!(sse_text.contains("id: boot-1:1\nevent: daemon\n"));
    assert!(sse_text.contains("Remote operation failed; inspect host diagnostics"));
    assert!(!sse_text.contains("host-secret-detail"));

    let with_origin = client
        .post(format!("{base}/api/v1/admin/ping"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(with_origin.status(), reqwest::StatusCode::FORBIDDEN);

    let with_cross_site = client
        .post(format!("{base}/api/v1/admin/ping"))
        .header("host", "mail.example.test")
        .header("sec-fetch-site", "cross-site")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(with_cross_site.status(), reqwest::StatusCode::FORBIDDEN);

    for (method, path) in [
        (reqwest::Method::GET, "/api/v1/auth/local-token"),
        (reqwest::Method::GET, "/api/v1/admin/diagnostics"),
        (reqwest::Method::POST, "/api/v1/mail/attachments/open"),
        (reqwest::Method::POST, "/api/v1/mail/attachments/download"),
    ] {
        let blocked = client
            .request(method, format!("{base}{path}"))
            .header("host", "mail.example.test")
            .header("authorization", &bearer)
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), reqwest::StatusCode::FORBIDDEN, "{path}");
    }

    let invalid = client
        .post(format!("{base}/api/v1/admin/ping"))
        .header("host", "mail.example.test")
        .header(
            "authorization",
            format!("Bearer raycast-client:{}", "d".repeat(64)),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), reqwest::StatusCode::UNAUTHORIZED);
    let content_type = invalid
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(content_type.contains("application/json"), "{content_type}");
    let body: serde_json::Value = invalid.json().await.unwrap();
    assert_eq!(body["code"], "unauthorized");

    let recorded = remote_reads.lock().unwrap().clone();
    assert!(recorded.iter().any(|item| item == "Ping"));
    assert!(recorded.iter().any(|item| item == "SyncAll"));
    assert_eq!(auth_calls.load(Ordering::SeqCst), 2);

    http.abort();
    ipc.abort();
}

#[tokio::test]
async fn bare_remote_gateway_serves_native_bearer_api_and_ready_while_hiding_unauthenticated_paths()
{
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("bare-native-gateway.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let draining = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let draining_bg = draining.clone();
    let touch_denials = Arc::new(AtomicUsize::new(0));
    let touch_denials_bg = touch_denials.clone();
    let secret = "e".repeat(64);
    let draining_secret = "9".repeat(64);
    let expected_secret = secret.clone();
    let expected_draining_secret = draining_secret.clone();

    let ipc = tokio::spawn(async move {
        while let Ok((io, _)) = listener.accept().await {
            let draining_bg = draining_bg.clone();
            let touch_denials_bg = touch_denials_bg.clone();
            let expected_secret = expected_secret.clone();
            let expected_draining_secret = expected_draining_secret.clone();
            tokio::spawn(async move {
                let mut framed = Framed::new(io, IpcCodec::new());
                while let Some(Ok(frame)) = framed.next().await {
                    let is_draining = draining_bg.load(Ordering::SeqCst);
                    let response = match &frame.payload {
                        IpcPayload::Request(IpcRequest::DeclareClient { .. }) => IpcResponse::Ok {
                            data: ResponseData::Ack,
                        },
                        IpcPayload::Request(IpcRequest::GetDaemonIdentity) => IpcResponse::Ok {
                            data: ResponseData::DaemonIdentity {
                                protocol_version: IPC_PROTOCOL_VERSION,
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
                                } if (client_id == "raycast-bare"
                                    && mail_secret.expose() == expected_secret)
                                    || (client_id == "raycast-draining"
                                        && mail_secret.expose() == expected_draining_secret) =>
                                {
                                    IpcResponse::Ok {
                                        data: ResponseData::RemoteAuthority {
                                            response: RemoteResponse::Client {
                                                client: RegisteredClient {
                                                    client_id: client_id.clone(),
                                                    name: "Raycast".into(),
                                                    capabilities: vec![RemoteCapability::MailRead],
                                                    created_at: 0,
                                                    expires_at: i64::MAX,
                                                    revoked_at: None,
                                                },
                                                dry_run: false,
                                            },
                                        },
                                    }
                                }
                                RemoteRequest::TouchSession { client_id, .. } if !is_draining => {
                                    IpcResponse::Ok {
                                        data: ResponseData::RemoteAuthority {
                                            response: RemoteResponse::Client {
                                                client: RegisteredClient {
                                                    client_id: client_id.clone(),
                                                    name: "Raycast".into(),
                                                    capabilities: vec![RemoteCapability::MailRead],
                                                    created_at: 0,
                                                    expires_at: i64::MAX,
                                                    revoked_at: None,
                                                },
                                                dry_run: false,
                                            },
                                        },
                                    }
                                }
                                RemoteRequest::TouchSession { .. } => {
                                    touch_denials_bg.fetch_add(1, Ordering::SeqCst);
                                    IpcResponse::Error {
                                        message: "Remote authority denied".into(),
                                        kind: IpcErrorKind::Auth,
                                        code: "remote_authority_denied".into(),
                                        retryable: false,
                                        details: None,
                                    }
                                }
                                _ => IpcResponse::Error {
                                    message: "Remote authority denied".into(),
                                    kind: IpcErrorKind::Auth,
                                    code: "remote_authority_denied".into(),
                                    retryable: false,
                                    details: None,
                                },
                            }
                        }
                        IpcPayload::Request(IpcRequest::RemoteRead {
                            client_id,
                            mail_secret,
                            request,
                            ..
                        }) => {
                            assert!(
                                (client_id == "raycast-bare"
                                    && mail_secret.expose() == expected_secret)
                                    || (client_id == "raycast-draining"
                                        && mail_secret.expose() == expected_draining_secret)
                            );
                            match &**request {
                                IpcRequest::GetRemoteReady => IpcResponse::Ok {
                                    data: ResponseData::RemoteReady {
                                        protocol_version: IPC_PROTOCOL_VERSION,
                                        min_protocol_version: Some(
                                            mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                                        ),
                                        host_id: "host-bare".into(),
                                        workspace: mxr_protocol::ArchiveWorkspaceData {
                                            workspace_id: "ws-bare".into(),
                                            recovery_generation: "gen-bare".into(),
                                        },
                                        client_id: client_id.clone(),
                                        capabilities: vec![RemoteCapability::MailRead],
                                        accepting_mail: !is_draining,
                                        shutdown_deadline_at: is_draining.then_some(1234),
                                        boot_id: "boot-bare".into(),
                                        attachment_transfer_supported: true,
                                        draft_attachment_upload_supported: true,
                                        draft_revision_supported: true,
                                        send_outcome_supported: true,
                                    },
                                },
                                IpcRequest::Ping => IpcResponse::Ok {
                                    data: ResponseData::Pong,
                                },
                                other => panic!("unexpected remote request {other:?}"),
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

    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = tcp.local_addr().unwrap();
    let http = tokio::spawn(async move {
        axum::serve(tcp, crate::remote_gateway::router(socket))
            .await
            .unwrap();
    });

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");
    let bearer = format!("Bearer raycast-bare:{secret}");

    for path in [
        "/api/v1/remote/ready",
        "/api/v1/admin/ping",
        "/api/v1/auth/local-token",
        "/api/v1/remote/browser-launch",
    ] {
        let res = client.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(res.status(), reqwest::StatusCode::NOT_FOUND, "{path}");
    }

    let ready = client
        .get(format!("{base}/api/v1/remote/ready"))
        .header("host", "nixos.example-tailnet.ts.net:8443")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(ready.status(), reqwest::StatusCode::OK);
    let ready_json: serde_json::Value = ready.json().await.unwrap();
    assert_eq!(ready_json["host_id"], "host-bare");
    assert_eq!(ready_json["client_id"], "raycast-bare");
    assert_eq!(ready_json["workspace"]["workspace_id"], "ws-bare");
    assert_eq!(ready_json["workspace"]["recovery_generation"], "gen-bare");
    assert_eq!(ready_json["capabilities"], serde_json::json!(["mail_read"]));
    assert_eq!(ready_json["accepting_mail"], true);
    assert_eq!(ready_json["web_enabled"], false);

    let ping = client
        .post(format!("{base}/api/v1/admin/ping"))
        .header("host", "nixos.example-tailnet.ts.net:8443")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(ping.status(), reqwest::StatusCode::OK);

    let with_origin = client
        .get(format!("{base}/api/v1/remote/ready"))
        .header("origin", "https://attacker.example")
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(with_origin.status(), reqwest::StatusCode::FORBIDDEN);

    let blocked = client
        .get(format!("{base}/api/v1/auth/local-token"))
        .header("authorization", &bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), reqwest::StatusCode::FORBIDDEN);

    let bad = client
        .get(format!("{base}/api/v1/remote/ready"))
        .header(
            "authorization",
            format!("Bearer raycast-bare:{}", "f".repeat(64)),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::UNAUTHORIZED);

    draining.store(true, Ordering::SeqCst);
    let draining_bearer = format!("Bearer raycast-draining:{draining_secret}");
    let denials_before = touch_denials.load(Ordering::SeqCst);
    let draining_ready = client
        .get(format!("{base}/api/v1/remote/ready"))
        .header("host", "nixos.example-tailnet.ts.net:8443")
        .header("authorization", &draining_bearer)
        .send()
        .await
        .unwrap();
    assert!(
        touch_denials.load(Ordering::SeqCst) > denials_before,
        "draining readiness check must exercise a rejected TouchSession"
    );
    assert_eq!(draining_ready.status(), reqwest::StatusCode::OK);
    let draining_json: serde_json::Value = draining_ready.json().await.unwrap();
    assert_eq!(draining_json["accepting_mail"], false);
    assert_eq!(draining_json["web_enabled"], false);

    let draining_ping = client
        .post(format!("{base}/api/v1/admin/ping"))
        .header("host", "nixos.example-tailnet.ts.net:8443")
        .header("authorization", &draining_bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(
        draining_ping.status(),
        reqwest::StatusCode::SERVICE_UNAVAILABLE
    );

    http.abort();
    ipc.abort();
}

#[tokio::test]
async fn passkey_status_browser_approval_and_qr_ticket_flows_issue_browser_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("passkey-flow.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let owner_secret = "a".repeat(64);
    let owner_session_id = uuid::Uuid::now_v7().to_string();
    let owner_cookie = format!("{COOKIE}=browser:{owner_session_id}:{owner_secret}");
    let bearer_secret = "b".repeat(64);
    let approval_secret = "c".repeat(64);
    let approved_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let approved_flag_ipc = approved_flag.clone();
    let issued_ticket = "d".repeat(64);
    let issued_ticket_ipc = issued_ticket.clone();
    let owner_secret_ipc = owner_secret.clone();
    let owner_session_ipc = owner_session_id.clone();
    let approval_secret_ipc = approval_secret.clone();

    let ipc = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let approved_flag = approved_flag_ipc.clone();
            let issued_ticket = issued_ticket_ipc.clone();
            let owner_secret = owner_secret_ipc.clone();
            let owner_session = owner_session_ipc.clone();
            let approval_secret = approval_secret_ipc.clone();
            tokio::spawn(async move {
                let mut framed = Framed::new(stream, IpcCodec::new());
                while let Some(Ok(message)) = framed.next().await {
                    let IpcPayload::Request(request) = message.payload else {
                        continue;
                    };
                    let data = match request {
                        IpcRequest::DeclareClient { .. } => ResponseData::Ack,
                        IpcRequest::GetDaemonIdentity => ResponseData::DaemonIdentity {
                            protocol_version: IPC_PROTOCOL_VERSION,
                            daemon_version: env!("CARGO_PKG_VERSION").into(),
                            daemon_build_id: mxr_client::current_daemon_build_id(),
                            daemon_pid: 1,
                        },
                        IpcRequest::RemoteAuthority { request } => match request {
                            RemoteRequest::ListPasskeys => ResponseData::RemoteAuthority {
                                response: RemoteResponse::Passkeys {
                                    passkeys: Vec::new(),
                                    workspace_id: Some(uuid::Uuid::now_v7().to_string()),
                                },
                            },
                            RemoteRequest::CancelBrowserApproval { .. }
                            | RemoteRequest::RevokeBrowserSession { .. } => {
                                ResponseData::RemoteAuthority {
                                    response: RemoteResponse::Deleted,
                                }
                            }
                            RemoteRequest::HasPasskeys => ResponseData::RemoteAuthority {
                                response: RemoteResponse::HasPasskeys {
                                    has_passkeys: true,
                                    workspace_id: Some(uuid::Uuid::now_v7().to_string()),
                                },
                            },
                            RemoteRequest::Authenticate {
                                client_id,
                                mail_secret,
                            } if client_id == format!("browser:{owner_session}")
                                && mail_secret.expose() == owner_secret =>
                            {
                                ResponseData::RemoteAuthority {
                                    response: RemoteResponse::Client {
                                        client: RegisteredClient {
                                            capabilities: vec![
                                                RemoteCapability::MailRead,
                                                RemoteCapability::MailSend,
                                                RemoteCapability::MailTriage,
                                                RemoteCapability::MailAi,
                                            ],
                                            client_id: format!("host-browser:{owner_session}"),
                                            name: "Owner Browser".into(),
                                            created_at: 100,
                                            expires_at: 9_999_999_999,
                                            revoked_at: None,
                                        },
                                        dry_run: false,
                                    },
                                }
                            }
                            RemoteRequest::TouchSession { .. } => ResponseData::RemoteAuthority {
                                response: RemoteResponse::Client {
                                    client: RegisteredClient {
                                        capabilities: vec![
                                            RemoteCapability::MailRead,
                                            RemoteCapability::MailSend,
                                            RemoteCapability::MailTriage,
                                            RemoteCapability::MailAi,
                                        ],
                                        client_id: format!("host-browser:{owner_session}"),
                                        name: "Owner Browser".into(),
                                        created_at: 100,
                                        expires_at: 9_999_999_999,
                                        revoked_at: None,
                                    },
                                    dry_run: false,
                                },
                            },
                            RemoteRequest::StartBrowserApproval { device_name } => {
                                ResponseData::RemoteAuthority {
                                    response: RemoteResponse::BrowserApprovalStarted {
                                        approval: mxr_core::PendingBrowserApproval {
                                            request_id: "req-1".into(),
                                            code: "K7M9-P2W4".into(),
                                            device_name,
                                            approved: false,
                                            created_at: 100,
                                            expires_at: 9_999_999_999,
                                        },
                                        claim_secret: RemoteSecret::new(approval_secret.clone()),
                                    },
                                }
                            }
                            RemoteRequest::ApproveBrowserApproval { request_id, .. } => {
                                approved_flag.store(true, Ordering::SeqCst);
                                ResponseData::RemoteAuthority {
                                    response: RemoteResponse::BrowserApproval {
                                        approval: mxr_core::PendingBrowserApproval {
                                            request_id,
                                            code: "K7M9-P2W4".into(),
                                            device_name: "Safari on iPhone".into(),
                                            approved: true,
                                            created_at: 100,
                                            expires_at: 9_999_999_999,
                                        },
                                    },
                                }
                            }
                            RemoteRequest::PollBrowserApproval { .. } => {
                                if approved_flag.load(Ordering::SeqCst) {
                                    ResponseData::RemoteAuthority {
                                        response: RemoteResponse::BrowserApprovalPoll {
                                            status: "approved".into(),
                                            session_id: Some(format!(
                                                "browser:{}",
                                                uuid::Uuid::now_v7()
                                            )),
                                            mail_secret: Some(RemoteSecret::new("e".repeat(64))),
                                            expires_at: Some(9_999_999_999),
                                        },
                                    }
                                } else {
                                    ResponseData::RemoteAuthority {
                                        response: RemoteResponse::BrowserApprovalPoll {
                                            status: "pending".into(),
                                            session_id: None,
                                            mail_secret: None,
                                            expires_at: None,
                                        },
                                    }
                                }
                            }
                            RemoteRequest::IssueQrTicket { .. } => ResponseData::RemoteAuthority {
                                response: RemoteResponse::QrTicket {
                                    ticket: RemoteSecret::new(issued_ticket.clone()),
                                    expires_at: 9_999_999_999,
                                },
                            },
                            RemoteRequest::ClaimQrTicket { ticket, .. }
                                if ticket.expose() == issued_ticket =>
                            {
                                ResponseData::RemoteAuthority {
                                    response: RemoteResponse::BrowserSession {
                                        session_id: format!("browser:{}", uuid::Uuid::now_v7()),
                                        mail_secret: RemoteSecret::new("f".repeat(64)),
                                        expires_at: 9_999_999_999,
                                    },
                                }
                            }
                            _ => {
                                let _ = framed
                                    .send(IpcMessage {
                                        expected_workspace: None,
                                        id: message.id,
                                        source: ClientKind::Daemon,
                                        payload: IpcPayload::Response(IpcResponse::Error {
                                            code: "denied".into(),
                                            message: "denied".into(),
                                            kind: IpcErrorKind::Auth,
                                            details: None,
                                            retryable: false,
                                        }),
                                    })
                                    .await;
                                continue;
                            }
                        },
                        _ => ResponseData::Pong,
                    };
                    let _ = framed
                        .send(IpcMessage {
                            expected_workspace: None,
                            id: message.id,
                            source: ClientKind::Daemon,
                            payload: IpcPayload::Response(IpcResponse::Ok { data }),
                        })
                        .await;
                }
            });
        }
    });

    let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = http_listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let app = router(socket, "https://mail.example.test").unwrap();
    let http = tokio::spawn(async move {
        axum::serve(http_listener, app).await.unwrap();
    });

    let client = reqwest::Client::new();

    let status = client
        .get(format!("{base}/api/v1/remote/auth/status"))
        .header("host", "mail.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(status.status(), reqwest::StatusCode::OK);
    let status_json: serde_json::Value = status.json().await.unwrap();
    assert_eq!(status_json["has_passkeys"], true);
    assert_eq!(status_json["rp_id"], "mail.example.test");

    let css = client
        .get(format!("{base}/api/v1/remote/auth/signin.css"))
        .header("host", "mail.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(css.status(), reqwest::StatusCode::OK);
    let js = client
        .get(format!("{base}/api/v1/remote/auth/signin.js"))
        .header("host", "mail.example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(js.status(), reqwest::StatusCode::OK);

    let passkey_start = client
        .post(format!("{base}/api/v1/remote/auth/passkey/start"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(passkey_start.status(), reqwest::StatusCode::OK);
    let pk_json: serde_json::Value = passkey_start.json().await.unwrap();
    assert!(pk_json["ceremony_id"].is_string());
    assert_eq!(pk_json["options"]["rpId"], "mail.example.test");

    let start_approval = client
        .post(format!("{base}/api/v1/remote/auth/approval/start"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .json(&serde_json::json!({ "device_name": "Safari on iPhone" }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_approval.status(), reqwest::StatusCode::OK);
    let app_json: serde_json::Value = start_approval.json().await.unwrap();
    assert_eq!(app_json["code"], "K7M9-P2W4");

    let poll_pending = client
        .post(format!("{base}/api/v1/remote/auth/approval/poll"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .json(&serde_json::json!({
            "request_id": "req-1",
            "claim_secret": approval_secret,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(poll_pending.status(), reqwest::StatusCode::OK);
    assert_eq!(
        poll_pending.json::<serde_json::Value>().await.unwrap()["status"],
        "pending"
    );

    let approve = client
        .post(format!(
            "{base}/api/v1/remote/access/browser-approvals/req-1/approve"
        ))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .header("cookie", &owner_cookie)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(approve.status(), reqwest::StatusCode::OK);

    let poll_done = client
        .post(format!("{base}/api/v1/remote/auth/approval/poll"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .json(&serde_json::json!({
            "request_id": "req-1",
            "claim_secret": approval_secret,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(poll_done.status(), reqwest::StatusCode::OK);
    assert!(poll_done
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("__Host-mxr-session=browser:"));
    assert_eq!(
        poll_done.headers().get("clear-site-data").unwrap(),
        "\"cache\", \"storage\""
    );

    let bearer_blocked = client
        .get(format!("{base}/api/v1/remote/access/overview"))
        .header("host", "mail.example.test")
        .header("authorization", format!("Bearer cli-1:{bearer_secret}"))
        .send()
        .await
        .unwrap();
    assert_eq!(bearer_blocked.status(), reqwest::StatusCode::UNAUTHORIZED);

    let qr_res = client
        .post(format!("{base}/api/v1/remote/access/qr"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .header("cookie", &owner_cookie)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(qr_res.status(), reqwest::StatusCode::OK);
    let qr_json: serde_json::Value = qr_res.json().await.unwrap();
    assert!(qr_json["url"]
        .as_str()
        .unwrap()
        .starts_with("https://mail.example.test/#mxr-ticket="));
    assert!(qr_json["svg"].as_str().unwrap().contains("<svg"));

    let qr_claim = client
        .post(format!("{base}/api/v1/remote/auth/qr/claim"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .json(&serde_json::json!({ "ticket": issued_ticket }))
        .send()
        .await
        .unwrap();
    assert_eq!(qr_claim.status(), reqwest::StatusCode::OK);
    assert!(qr_claim
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("__Host-mxr-session=browser:"));

    let reg_start = client
        .post(format!("{base}/api/v1/remote/access/passkeys/start"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .header("cookie", &owner_cookie)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(reg_start.status(), reqwest::StatusCode::OK);
    let reg_json: serde_json::Value = reg_start.json().await.unwrap();
    assert_eq!(
        reg_json["options"]["authenticatorSelection"]["residentKey"],
        "required"
    );
    assert_eq!(
        reg_json["options"]["authenticatorSelection"]["requireResidentKey"],
        true
    );

    let cancel_res = client
        .post(format!("{base}/api/v1/remote/auth/approval/cancel"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .json(&serde_json::json!({
            "request_id": "req-1",
            "claim_secret": approval_secret,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(cancel_res.status(), reqwest::StatusCode::OK);

    let sign_out_res = client
        .post(format!("{base}/api/v1/remote/access/sign-out"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .header("cookie", &owner_cookie)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(sign_out_res.status(), reqwest::StatusCode::OK);
    assert!(sign_out_res
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("Max-Age=0"));
    assert_eq!(
        sign_out_res.headers().get("clear-site-data").unwrap(),
        "\"cache\", \"storage\""
    );

    let ip_router = router(dir.path().join("daemon.sock"), "https://127.0.0.1:8443").unwrap();
    let ip_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ip_addr = ip_listener.local_addr().unwrap();
    let ip_http = tokio::spawn(async move {
        axum::serve(ip_listener, ip_router).await.unwrap();
    });
    let ip_status = client
        .get(format!("http://{ip_addr}/api/v1/remote/auth/status"))
        .header("host", "127.0.0.1:8443")
        .send()
        .await
        .unwrap();
    assert_eq!(ip_status.status(), reqwest::StatusCode::OK);
    let ip_json: serde_json::Value = ip_status.json().await.unwrap();
    assert_eq!(ip_json["has_passkeys"], false);
    assert_eq!(ip_json["passkeys_supported"], false);
    assert!(ip_json["rp_id"].is_null());
    ip_http.abort();

    http.abort();
    ipc.abort();
}

#[tokio::test]
async fn browser_sign_in_accepts_reusable_access_key_renders_errors_and_rate_limits() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("key-login.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let key_id = uuid::Uuid::now_v7().to_string();
    let key_secret = "a".repeat(64);
    let session_secret = "b".repeat(64);
    let expected_id = key_id.clone();
    let expected_secret = key_secret.clone();
    let issued_secret = session_secret.clone();

    let ipc = tokio::spawn(async move {
        while let Ok((io, _)) = listener.accept().await {
            let expected_id = expected_id.clone();
            let expected_secret = expected_secret.clone();
            let issued_secret = issued_secret.clone();
            tokio::spawn(async move {
                let mut framed = Framed::new(io, IpcCodec::new());
                while let Some(Ok(frame)) = framed.next().await {
                    let response = match &frame.payload {
                        IpcPayload::Request(IpcRequest::DeclareClient { .. }) => IpcResponse::Ok {
                            data: ResponseData::Ack,
                        },
                        IpcPayload::Request(IpcRequest::GetDaemonIdentity) => IpcResponse::Ok {
                            data: ResponseData::DaemonIdentity {
                                protocol_version: IPC_PROTOCOL_VERSION,
                                daemon_version: env!("CARGO_PKG_VERSION").into(),
                                daemon_build_id: mxr_client::current_daemon_build_id(),
                                daemon_pid: 1,
                            },
                        },
                        IpcPayload::Request(IpcRequest::RemoteAuthority {
                            request:
                                RemoteRequest::ClaimBrowserKey {
                                    client_id,
                                    mail_secret,
                                    ..
                                },
                        }) => {
                            if client_id == &expected_id && mail_secret.expose() == expected_secret
                            {
                                IpcResponse::Ok {
                                    data: ResponseData::RemoteAuthority {
                                        response: RemoteResponse::BrowserSession {
                                            session_id: format!("browser:{}", uuid::Uuid::now_v7()),
                                            mail_secret: RemoteSecret::new(issued_secret.clone()),
                                            expires_at: chrono::Utc::now().timestamp() + 3600,
                                        },
                                    },
                                }
                            } else {
                                IpcResponse::Error {
                                    message: "Remote authority denied".into(),
                                    kind: IpcErrorKind::Auth,
                                    code: "remote_authority_denied".into(),
                                    retryable: false,
                                    details: None,
                                }
                            }
                        }
                        _ => IpcResponse::Error {
                            message: "Remote authority denied".into(),
                            kind: IpcErrorKind::Auth,
                            code: "remote_authority_denied".into(),
                            retryable: false,
                            details: None,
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
                        break;
                    }
                }
            });
        }
    });

    let app = router(socket, "https://mail.example.test").unwrap();
    let http_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = http_listener.local_addr().unwrap();
    let http = tokio::spawn(async move {
        axum::serve(http_listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    let bad = client
        .post(format!("{base}/api/v1/remote/browser-session"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .form(&[("code", "not-a-valid-key")])
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), reqwest::StatusCode::UNAUTHORIZED);
    let bad_html = bad.text().await.unwrap();
    assert!(bad_html.contains("role=\"alert\""));
    assert!(bad_html.contains("invalid or expired"));

    let ok = client
        .post(format!("{base}/api/v1/remote/browser-session"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .form(&[("code", format!("  {key_id}:{key_secret}\n"))])
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::SEE_OTHER);
    let set_cookie = ok
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert!(set_cookie.contains("__Host-mxr-session=browser:"));
    assert!(set_cookie.contains(&session_secret));

    for _ in 0..MAX_SIGN_IN_FAILURES {
        let fail = client
            .post(format!("{base}/api/v1/remote/browser-session"))
            .header("host", "mail.example.test")
            .header("origin", "https://mail.example.test")
            .form(&[("code", format!("{key_id}:{}", "f".repeat(64)))])
            .send()
            .await
            .unwrap();
        assert_eq!(fail.status(), reqwest::StatusCode::UNAUTHORIZED);
    }
    let throttled = client
        .post(format!("{base}/api/v1/remote/browser-session"))
        .header("host", "mail.example.test")
        .header("origin", "https://mail.example.test")
        .form(&[("code", format!("{key_id}:{key_secret}"))])
        .send()
        .await
        .unwrap();
    assert_eq!(throttled.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert!(throttled.text().await.unwrap().contains("Too many failed"));

    http.abort();
    ipc.abort();
}

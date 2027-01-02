//! Exercise the paired WebSocket boundary with synthetic registration proof.
use super::*;
use futures::SinkExt;
use mxr_protocol::{ArchiveWorkspaceData, ResponseData, IPC_PROTOCOL_VERSION};
use std::sync::{Arc, Mutex};
use tokio::net::{TcpListener, UnixListener};
use tokio_tungstenite::{tungstenite::client::IntoClientRequest, MaybeTlsStream, WebSocketStream};
use tokio_util::codec::Framed;

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

struct Fixture {
    _dir: tempfile::TempDir,
    url: String,
    seen: Arc<Mutex<Vec<IpcMessage>>>,
    ipc: tokio::task::JoinHandle<()>,
    http: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.http.abort();
        self.ipc.abort();
    }
}

fn owner() -> ArchiveWorkspaceData {
    ArchiveWorkspaceData {
        workspace_id: "synthetic-workspace".into(),
        recovery_generation: "synthetic-generation".into(),
    }
}

async fn fixture(missing_profile: bool) -> Fixture {
    let dir = tempfile::tempdir().expect("temp");
    let socket = dir.path().join("ipc.sock");
    let listener = UnixListener::bind(&socket).expect("ipc listener");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let records = seen.clone();
    let ipc = tokio::spawn(async move {
        while let Ok((io, _)) = listener.accept().await {
            let records = records.clone();
            tokio::spawn(async move {
                let mut framed = Framed::new(io, IpcCodec::new());
                while let Some(Ok(frame)) = framed.next().await {
                    records.lock().expect("records").push(frame.clone());
                    let response = match &frame.payload {
                        IpcPayload::Request(Request::DeclareClient { kind, .. }) if missing_profile && *kind == ClientKind::Mcp =>
                            Response::error_kinded("missing host profile", mxr_protocol::IpcErrorKind::Policy),
                        IpcPayload::Request(Request::DeclareClient { kind, protocol_version }) => {
                            assert_eq!(*kind, frame.source);
                            assert_eq!(*protocol_version, IPC_PROTOCOL_VERSION);
                            Response::Ok { data: ResponseData::Ack }
                        }
                        IpcPayload::Request(Request::GetDaemonIdentity) => Response::Ok { data: ResponseData::DaemonIdentity {
                            protocol_version: IPC_PROTOCOL_VERSION,
                            daemon_version: env!("CARGO_PKG_VERSION").into(),
                            daemon_build_id: mxr_sdk::current_daemon_build_id(),
                            daemon_pid: 1,
                        } },
                        IpcPayload::Request(Request::GetStatus) => Response::Ok { data: serde_json::from_value(serde_json::json!({
                            "kind":"Status", "uptime_secs":0, "accounts":[], "total_messages":0,
                            "protocol_version":IPC_PROTOCOL_VERSION, "daemon_version":env!("CARGO_PKG_VERSION"),
                            "daemon_build_id":mxr_sdk::current_daemon_build_id(),
                        })).expect("status") },
                        IpcPayload::Request(Request::RemoteRead { client_id, mail_secret, request, .. }) => {
                            assert_eq!(client_id, "synthetic-client");
                            assert_eq!(mail_secret.expose(), "a".repeat(64));
                            let data = match &**request {
                                Request::GetRemoteReady => ResponseData::RemoteReady {
                                    accepting_mail: true,
                                    boot_id: "synthetic-boot".into(),
                                    shutdown_deadline_at: None,
                                    protocol_version: IPC_PROTOCOL_VERSION,
                                    min_protocol_version: Some(
                                        mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                                    ),
                                    host_id: "synthetic-host".into(), workspace: owner(), client_id: client_id.clone(),
                                    capabilities: vec![mxr_core::RemoteCapability::MailRead, mxr_core::RemoteCapability::RemoteAdmin], attachment_transfer_supported: false, draft_attachment_upload_supported: false, draft_revision_supported: false, send_outcome_supported: false,
                                },
                                Request::Ping => ResponseData::Pong,
                                Request::Unsubscribe { .. } => ResponseData::UnsubscribePage {
                                    url: "https://lists.example.com/leave".into(),
                                },
                                Request::GetTodoRunway { .. } => std::future::pending::<ResponseData>().await,
                                other => panic!("unexpected remote request {other:?}"),
                            };
                            Response::Ok { data }
                        }
                        IpcPayload::Request(Request::RemoteAuthority {
                            request: mxr_protocol::RemoteRequest::ClaimPairing { .. },
                        }) => Response::Ok {
                            data: ResponseData::RemoteAuthority {
                                response: mxr_protocol::RemoteResponse::Client {
                                    client: mxr_core::RegisteredClient {
                                        capabilities: vec![
                                            mxr_core::RemoteCapability::MailRead,
                                            mxr_core::RemoteCapability::RemoteAdmin,
                                        ],
                                        client_id: "synthetic-client".into(),
                                        name: "phone".into(),
                                        created_at: 1,
                                        expires_at: i64::MAX,
                                        revoked_at: None,
                                    },
                                    dry_run: false,
                                },
                            },
                        },
                        IpcPayload::Request(Request::RemoteAuthority { .. }) => {
                            Response::Ok { data: ResponseData::Ack }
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
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("http listener");
    let addr = listener.local_addr().expect("address");
    let http = tokio::spawn(async move {
        axum::serve(listener, router(socket)).await.expect("serve");
    });
    Fixture {
        _dir: dir,
        url: format!("ws://{addr}/api/v1/remote/ipc"),
        seen,
        ipc,
        http,
    }
}

async fn connect(fixture: &Fixture) -> Socket {
    let mut request = fixture.url.clone().into_client_request().expect("request");
    request.headers_mut().insert(
        "authorization",
        format!("Bearer synthetic-client:{}", "a".repeat(64))
            .parse()
            .expect("proof"),
    );
    tokio_tungstenite::connect_async(request)
        .await
        .expect("websocket")
        .0
}

fn encode(
    id: u64,
    source: ClientKind,
    request: Request,
) -> tokio_tungstenite::tungstenite::Message {
    let mut bytes = BytesMut::new();
    IpcCodec::new()
        .encode(
            IpcMessage {
                expected_workspace: Some(owner()),
                id,
                source,
                payload: IpcPayload::Request(request),
            },
            &mut bytes,
        )
        .expect("encode");
    tokio_tungstenite::tungstenite::Message::Binary(bytes.freeze())
}

async fn receive(socket: &mut Socket) -> IpcMessage {
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await
        .expect("response deadline")
        .expect("open")
        .expect("frame");
    let tokio_tungstenite::tungstenite::Message::Binary(bytes) = frame else {
        panic!("expected IPC response");
    };
    IpcCodec::new()
        .decode(&mut BytesMut::from(&bytes[..]))
        .expect("decode")
        .expect("IPC frame")
}

#[tokio::test]
async fn paired_gateway_preserves_declared_kind_proof_and_workspace_and_rejects_switches() {
    let fixture = fixture(false).await;
    for kind in [
        ClientKind::Cli,
        ClientKind::Web,
        ClientKind::Agent,
        ClientKind::Mcp,
    ] {
        let mut socket = connect(&fixture).await;
        socket
            .send(encode(
                1,
                kind,
                Request::DeclareClient {
                    kind,
                    protocol_version: IPC_PROTOCOL_VERSION,
                },
            ))
            .await
            .expect("declare");
        assert!(matches!(
            receive(&mut socket).await.payload,
            IpcPayload::Response(Response::Ok {
                data: ResponseData::Ack
            })
        ));
        socket
            .send(encode(2, kind, Request::Ping))
            .await
            .expect("ping");
        assert!(matches!(
            receive(&mut socket).await.payload,
            IpcPayload::Response(Response::Ok {
                data: ResponseData::Pong
            })
        ));
        let before = {
            let records = fixture.seen.lock().expect("records");
            let frame = records.last().expect("remote ping");
            assert_eq!(frame.source, kind);
            assert!(
                matches!(&frame.payload, IpcPayload::Request(Request::RemoteRead { expected_workspace, request, .. })
                if expected_workspace.as_ref() == Some(&owner()) && matches!(&**request, Request::Ping))
            );
            records.len()
        };
        let conflict = if kind == ClientKind::Cli {
            ClientKind::Web
        } else {
            ClientKind::Cli
        };
        socket
            .send(encode(3, conflict, Request::Ping))
            .await
            .expect("conflict");
        assert!(matches!(
            receive(&mut socket).await.payload,
            IpcPayload::Response(Response::Error {
                kind: mxr_protocol::IpcErrorKind::Policy,
                ..
            })
        ));
        assert_eq!(
            fixture.seen.lock().expect("records").len(),
            before,
            "conflicting identity reached daemon admission"
        );
        socket.close(None).await.expect("close");
    }
}

#[tokio::test]
async fn paired_gateway_hides_the_admin_grant_from_peers_that_cannot_decode_it() {
    let fixture = fixture(false).await;
    for (protocol_version, expected) in [
        (
            mxr_protocol::REMOTE_ADMIN_PROTOCOL_VERSION - 1,
            vec![mxr_core::RemoteCapability::MailRead],
        ),
        (
            IPC_PROTOCOL_VERSION,
            vec![
                mxr_core::RemoteCapability::MailRead,
                mxr_core::RemoteCapability::RemoteAdmin,
            ],
        ),
        (
            IPC_PROTOCOL_VERSION + 1,
            vec![
                mxr_core::RemoteCapability::MailRead,
                mxr_core::RemoteCapability::RemoteAdmin,
            ],
        ),
    ] {
        let mut socket = connect(&fixture).await;
        socket
            .send(encode(
                1,
                ClientKind::Cli,
                Request::DeclareClient {
                    kind: ClientKind::Cli,
                    protocol_version,
                },
            ))
            .await
            .expect("declare");
        receive(&mut socket).await;
        socket
            .send(encode(2, ClientKind::Cli, Request::GetRemoteReady))
            .await
            .expect("ready");
        let IpcPayload::Response(Response::Ok {
            data: ResponseData::RemoteReady { capabilities, .. },
        }) = receive(&mut socket).await.payload
        else {
            panic!("expected readiness");
        };
        assert_eq!(capabilities, expected, "protocol {protocol_version}");
        socket.close(None).await.expect("close");
    }
}

#[tokio::test]
async fn pairing_claim_hides_the_admin_grant_unless_the_client_declares_it_can_decode_it() {
    let fixture = fixture(false).await;
    let base = fixture
        .url
        .replace("ws://", "http://")
        .replace("/api/v1/remote/ipc", "/api/v1/remote/pairings");
    let claim = serde_json::json!({
        "action": "ClaimPairing",
        "request_id": "pairing-1",
        "mail_secret": "a".repeat(64),
        "cleanup_secret": "b".repeat(64),
    });
    let client = reqwest::Client::new();
    for (header, expected) in [
        (None, serde_json::json!(["mail_read"])),
        (Some("38"), serde_json::json!(["mail_read"])),
        (Some("not-a-version"), serde_json::json!(["mail_read"])),
        (Some("39"), serde_json::json!(["mail_read", "remote_admin"])),
    ] {
        let mut request = client.post(&base).json(&claim);
        if let Some(header) = header {
            request = request.header(mxr_protocol::PEER_PROTOCOL_HEADER, header);
        }
        let response = request.send().await.expect("claim");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: serde_json::Value = response.json().await.expect("claim JSON");
        assert_eq!(
            body["data"]["response"]["client"]["capabilities"], expected,
            "header {header:?}"
        );
        assert!(serde_json::from_value::<Response>(body).is_ok());
    }
}

#[tokio::test]
async fn paired_gateway_hands_older_peers_an_unsubscribe_page_as_a_failure_they_can_decode() {
    let fixture = fixture(false).await;
    for protocol_version in [
        mxr_protocol::UNSUBSCRIBE_PAGE_PROTOCOL_VERSION - 1,
        IPC_PROTOCOL_VERSION,
    ] {
        let mut socket = connect(&fixture).await;
        socket
            .send(encode(
                1,
                ClientKind::Cli,
                Request::DeclareClient {
                    kind: ClientKind::Cli,
                    protocol_version,
                },
            ))
            .await
            .expect("declare");
        receive(&mut socket).await;
        socket
            .send(encode(
                2,
                ClientKind::Cli,
                Request::Unsubscribe {
                    message_id: mxr_core::MessageId::new(),
                },
            ))
            .await
            .expect("unsubscribe");
        let IpcPayload::Response(response) = receive(&mut socket).await.payload else {
            panic!("expected a response");
        };
        if protocol_version >= mxr_protocol::UNSUBSCRIBE_PAGE_PROTOCOL_VERSION {
            assert!(
                matches!(&response, Response::Ok { data: ResponseData::UnsubscribePage { url } }
                    if url == "https://lists.example.com/leave"),
                "{response:?}"
            );
        } else {
            assert!(
                matches!(&response, Response::Error { code, details: Some(details), .. }
                    if code == "unsubscribe_open_page"
                        && details["url"] == "https://lists.example.com/leave"),
                "{response:?}"
            );
        }
        socket.close(None).await.expect("close");
    }
}

#[tokio::test]
async fn paired_gateway_reports_missing_host_profile_and_never_admits_undeclared_traffic() {
    let fixture = fixture(true).await;
    let mut socket = connect(&fixture).await;
    socket
        .send(encode(
            1,
            ClientKind::Mcp,
            Request::DeclareClient {
                kind: ClientKind::Mcp,
                protocol_version: IPC_PROTOCOL_VERSION,
            },
        ))
        .await
        .expect("declare");
    let response = receive(&mut socket).await;
    assert!(
        matches!(response.payload, IpcPayload::Response(Response::Error { kind: mxr_protocol::IpcErrorKind::Policy, message, .. })
        if message.contains("[agents.profiles.mcp]") && message.contains("reconnect"))
    );
    let mut socket = connect(&fixture).await;
    socket
        .send(encode(1, ClientKind::Cli, Request::Ping))
        .await
        .expect("undeclared request");
    let next = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await
        .expect("close");
    assert!(
        !matches!(
            next,
            Some(Ok(tokio_tungstenite::tungstenite::Message::Binary(_)))
        ),
        "undeclared peer received IPC data"
    );
    assert!(!fixture.seen.lock().expect("records").iter().any(|frame| matches!(&frame.payload,
        IpcPayload::Request(Request::RemoteRead { request, .. }) if matches!(&**request, Request::Ping))));
    let error = tokio_tungstenite::connect_async(&fixture.url)
        .await
        .expect_err("headerless clients cannot authenticate");
    assert!(error.to_string().contains("401"));
}

#[tokio::test]
async fn paired_gateway_reports_timeout_and_keeps_session_healthy_for_subsequent_requests() {
    let fixture = fixture(false).await;
    let mut socket = connect(&fixture).await;
    socket
        .send(encode(
            1,
            ClientKind::Cli,
            Request::DeclareClient {
                kind: ClientKind::Cli,
                protocol_version: IPC_PROTOCOL_VERSION,
            },
        ))
        .await
        .expect("declare");
    receive(&mut socket).await;
    socket
        .send(encode(
            2,
            ClientKind::Cli,
            Request::GetTodoRunway {
                account_id: None,
                mark_seen: false,
            },
        ))
        .await
        .expect("slow request");
    let reply = receive(&mut socket).await;
    assert_eq!(reply.id, 2);
    match reply.payload {
        IpcPayload::Response(Response::Error {
            message,
            code,
            retryable,
            ..
        }) => {
            assert_eq!(code, "remote_request_timeout");
            assert!(!retryable);
            assert!(message.starts_with("The request timed out"), "{message}");
            assert!(!message.contains("crashed"), "{message}");
        }
        other => panic!("expected a timeout error, got {other:?}"),
    }
    socket
        .send(encode(3, ClientKind::Cli, Request::Ping))
        .await
        .expect("follow-up ping");
    let follow_up = receive(&mut socket).await;
    assert_eq!(follow_up.id, 3);
    assert!(matches!(
        follow_up.payload,
        IpcPayload::Response(Response::Ok {
            data: ResponseData::Pong
        })
    ));
    socket.close(None).await.expect("close");
}

#[tokio::test]
async fn paired_gateway_dispatches_requests_concurrently_without_head_of_line_blocking() {
    let fixture = fixture(false).await;
    let mut socket = connect(&fixture).await;
    socket
        .send(encode(
            1,
            ClientKind::Cli,
            Request::DeclareClient {
                kind: ClientKind::Cli,
                protocol_version: IPC_PROTOCOL_VERSION,
            },
        ))
        .await
        .expect("declare");
    receive(&mut socket).await;

    socket
        .send(encode(
            2,
            ClientKind::Cli,
            Request::GetTodoRunway {
                account_id: None,
                mark_seen: false,
            },
        ))
        .await
        .expect("slow request");
    socket
        .send(encode(3, ClientKind::Cli, Request::Ping))
        .await
        .expect("fast ping");

    let first = receive(&mut socket).await;
    assert_eq!(first.id, 3);
    assert!(matches!(
        first.payload,
        IpcPayload::Response(Response::Ok {
            data: ResponseData::Pong
        })
    ));

    let second = receive(&mut socket).await;
    assert_eq!(second.id, 2);
    assert!(matches!(
        second.payload,
        IpcPayload::Response(Response::Error { code, .. }) if code == "remote_request_timeout"
    ));
    socket.close(None).await.expect("close");
}

#[tokio::test]
async fn paired_gateway_buffers_event_bursts_without_lagging() {
    let dir = tempfile::tempdir().expect("temp");
    let socket_path = dir.path().join("burst.sock");
    let listener = UnixListener::bind(&socket_path).expect("ipc listener");
    let (burst_tx, _) = tokio::sync::broadcast::channel::<DaemonEvent>(128);
    let burst_bg = burst_tx.clone();
    let ipc = tokio::spawn(async move {
        while let Ok((io, _)) = listener.accept().await {
            let mut rx = burst_bg.subscribe();
            tokio::spawn(async move {
                let mut framed = Framed::new(io, IpcCodec::new());
                let mut declared = false;
                loop {
                    tokio::select! {
                        frame = framed.next() => {
                            let Some(Ok(frame)) = frame else { return; };
                            let response = match &frame.payload {
                                IpcPayload::Request(Request::DeclareClient { .. }) => {
                                    declared = true;
                                    Response::Ok { data: ResponseData::Ack }
                                }
                                IpcPayload::Request(Request::GetDaemonIdentity) => Response::Ok {
                                    data: ResponseData::DaemonIdentity {
                                        protocol_version: IPC_PROTOCOL_VERSION,
                                        daemon_version: env!("CARGO_PKG_VERSION").into(),
                                        daemon_build_id: mxr_sdk::current_daemon_build_id(),
                                        daemon_pid: 1,
                                    },
                                },
                                IpcPayload::Request(Request::RemoteRead { client_id, request, .. }) => {
                                    let data = match &**request {
                                        Request::GetRemoteReady => ResponseData::RemoteReady {
                                            accepting_mail: true,
                                            boot_id: "burst-boot".into(),
                                            shutdown_deadline_at: None,
                                            protocol_version: IPC_PROTOCOL_VERSION,
                                            min_protocol_version: Some(
                                                mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
                                            ),
                                            host_id: "burst-host".into(),
                                            workspace: owner(),
                                            client_id: client_id.clone(),
                                            capabilities: vec![],
                                            attachment_transfer_supported: false,
                                            draft_attachment_upload_supported: false,
                                            draft_revision_supported: false,
                                            send_outcome_supported: false,
                                        },
                                        Request::Ping => ResponseData::Pong,
                                        other => panic!("unexpected remote request {other:?}"),
                                    };
                                    Response::Ok { data }
                                }
                                IpcPayload::Request(Request::RemoteAuthority { .. }) => Response::Ok {
                                    data: ResponseData::Ack,
                                },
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
                        event = rx.recv(), if declared => {
                            if let Ok(event) = event {
                                if framed
                                    .send(IpcMessage {
                                        expected_workspace: None,
                                        id: 0,
                                        source: ClientKind::Daemon,
                                        payload: IpcPayload::Event(event),
                                    })
                                    .await
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        }
                    }
                }
            });
        }
    });
    let tcp = TcpListener::bind("127.0.0.1:0").await.expect("http");
    let addr = tcp.local_addr().expect("addr");
    let http = tokio::spawn(async move {
        axum::serve(tcp, router(socket_path)).await.expect("serve");
    });

    let mut request = format!("ws://{addr}/api/v1/remote/ipc")
        .into_client_request()
        .expect("request");
    request.headers_mut().insert(
        "authorization",
        format!("Bearer synthetic-client:{}", "a".repeat(64))
            .parse()
            .expect("proof"),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.expect("ws");
    socket
        .send(encode(
            1,
            ClientKind::Cli,
            Request::DeclareClient {
                kind: ClientKind::Cli,
                protocol_version: IPC_PROTOCOL_VERSION,
            },
        ))
        .await
        .expect("declare");
    receive(&mut socket).await;

    for idx in 0..24 {
        let _ = burst_tx.send(DaemonEvent::SyncCompleted {
            account_id: mxr_core::AccountId::new(),
            messages_synced: idx,
        });
    }

    let mut received = 0usize;
    while received < 24 {
        let msg = receive(&mut socket).await;
        match msg.payload {
            IpcPayload::Event(DaemonEvent::SyncCompleted { .. }) => received += 1,
            IpcPayload::Event(DaemonEvent::EventsLagged { .. }) => {
                panic!("burst of 24 events should not collapse to EventsLagged");
            }
            other => panic!("unexpected frame {other:?}"),
        }
    }
    assert_eq!(received, 24);
    socket.close(None).await.expect("close");
    http.abort();
    ipc.abort();
}

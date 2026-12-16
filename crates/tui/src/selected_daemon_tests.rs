#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "owned fixtures assert directly"
)]
use crate::{
    client::DaemonSession,
    ipc::{ipc_call, spawn_ipc_worker_for_session},
};
use futures::{SinkExt, StreamExt};
use mxr_protocol::{
    ArchiveWorkspaceData, ClientKind, IpcCodec, IpcMessage, IpcPayload, Request, Response,
    ResponseData,
};
use tokio::net::TcpListener;
use tokio_util::codec::Framed;

pub(crate) async fn accept_declaration<S>(framed: &mut Framed<S, IpcCodec>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let frame = framed.next().await.expect("declaration").expect("decode");
    assert!(
        matches!(frame.payload, IpcPayload::Request(Request::DeclareClient { kind: ClientKind::Tui, protocol_version })
        if frame.source == ClientKind::Tui && protocol_version == mxr_protocol::IPC_PROTOCOL_VERSION)
    );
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
        .expect("declaration ack");
}

fn owner(workspace: &str) -> ArchiveWorkspaceData {
    ArchiveWorkspaceData {
        workspace_id: workspace.into(),
        recovery_generation: "original-generation".into(),
    }
}
fn status() -> ResponseData {
    serde_json::from_value(serde_json::json!({"kind":"Status","uptime_secs":0,"accounts":[],"total_messages":1,"workspace_owner_supported":true,"archive_recovery_supported":true,"protocol_version":mxr_protocol::IPC_PROTOCOL_VERSION,"daemon_version":"different-package","daemon_build_id":"different-build"})).unwrap()
}

#[tokio::test]
async fn legacy_worker_preserves_safety_request_across_reconnect() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("reviewed.bin");
    std::fs::write(&path, b"reviewed bytes").unwrap();
    let draft: mxr_core::Draft = serde_json::from_value(serde_json::json!({
        "id":mxr_core::DraftId::new(), "account_id":mxr_core::AccountId::new(), "revision":null,
        "intent":"new", "to":[], "cc":[], "bcc":[], "subject":"preview",
        "body_markdown":"synthetic", "attachments":[path], "managed_attachments":[], "inline_assets":[],
        "created_at":chrono::Utc::now(), "updated_at":chrono::Utc::now()
    })).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = mxr_client::SelectedDaemonTarget::new(
        mxr_client::TransportAddr::Tcp(listener.local_addr().unwrap()),
        None,
    );
    let writes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server_writes = writes.clone();
    let server = tokio::spawn(async move {
        for connection in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            let mut framed = Framed::new(stream, IpcCodec::new());
            accept_declaration(&mut framed).await;
            while let Some(Ok(message)) = framed.next().await {
                let IpcPayload::Request(request) = message.payload else {
                    panic!("request")
                };
                let mut close = false;
                let response = match request {
                    Request::GetStatus => Response::Ok { data: status() },
                    Request::GetArchiveWorkspace => Response::Ok {
                        data: ResponseData::ArchiveWorkspace {
                            workspace: owner("original"),
                        },
                    },
                    Request::GetRemoteReady => Response::error_kinded(
                        "Remote readiness requires authenticated admission",
                        mxr_protocol::IpcErrorKind::Auth,
                    ),
                    Request::PreviewDraft { .. } => panic!("legacy safety became paired preview"),
                    Request::CheckDraftSafety { draft, .. } => {
                        assert_eq!(draft.attachments.len(), 1);
                        close = connection == 0;
                        Response::Ok {
                            data: ResponseData::Ack,
                        }
                    }
                    _ => {
                        server_writes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        Response::error_kinded(
                            "Unexpected write",
                            mxr_protocol::IpcErrorKind::InvalidRequest,
                        )
                    }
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
                if close {
                    break;
                }
            }
        }
    });
    let (result_tx, mut results) = tokio::sync::mpsc::unbounded_channel();
    let worker = spawn_ipc_worker_for_session(
        DaemonSession {
            target,
            owner: Some(owner("original")),
        },
        result_tx,
    );
    for connection in 0..2 {
        tokio::time::timeout(std::time::Duration::from_secs(60), async {
            while let Some(result) = results.recv().await {
                if matches!(
                    result,
                    crate::async_result::AsyncResult::ConnectionState(
                        crate::app::ConnectionState::Connected
                    )
                ) {
                    return;
                }
            }
            panic!("worker stopped");
        })
        .await
        .unwrap();
        if connection == 0 {
            assert!(matches!(
                ipc_call(
                    &worker,
                    Request::CheckDraftSafety {
                        draft: draft.clone(),
                        context: Default::default()
                    }
                )
                .await
                .unwrap(),
                Response::Ok {
                    data: ResponseData::Ack
                }
            ));
        }
    }
    std::fs::write(&path, b"changed bytes").unwrap();
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        ipc_call(
            &worker,
            Request::CheckDraftSafety {
                draft,
                context: Default::default(),
            },
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(
        response,
        Response::Ok {
            data: ResponseData::Ack
        }
    ));
    assert_eq!(writes.load(std::sync::atomic::Ordering::SeqCst), 0);
    drop(worker);
    tokio::time::timeout(std::time::Duration::from_secs(60), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn safe_retry_stays_on_selected_target_and_refuses_replacement_owner() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = mxr_client::SelectedDaemonTarget::new(
        mxr_client::TransportAddr::parse(&format!("tcp://{}", listener.local_addr().unwrap()))
            .unwrap(),
        None,
    );
    let server = tokio::spawn(async move {
        let mut business_calls = 0;
        for workspace in ["original", "replacement"] {
            let (stream, _) = listener.accept().await.unwrap();
            let mut framed = Framed::new(stream, IpcCodec::new());
            accept_declaration(&mut framed).await;
            while let Some(Ok(message)) = framed.next().await {
                let IpcPayload::Request(request) = message.payload else {
                    panic!("request")
                };
                let data = match request {
                    Request::GetStatus => status(),
                    Request::GetArchiveWorkspace => ResponseData::ArchiveWorkspace {
                        workspace: owner(workspace),
                    },
                    Request::Ping => {
                        business_calls += 1;
                        assert_eq!(workspace, "original");
                        break;
                    }
                    other => panic!("unexpected {other:?}"),
                };
                framed
                    .send(IpcMessage {
                        id: message.id,
                        expected_workspace: None,
                        source: ClientKind::Daemon,
                        payload: IpcPayload::Response(Response::Ok { data }),
                    })
                    .await
                    .unwrap();
            }
        }
        business_calls
    });
    let (result_tx, _result_rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = spawn_ipc_worker_for_session(
        DaemonSession {
            target,
            owner: Some(owner("original")),
        },
        result_tx,
    );
    let error = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        ipc_call(&worker, Request::Ping),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("workspace or recovery generation changed"),
        "{error}"
    );
    drop(worker);
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(60), server)
            .await
            .unwrap()
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn failed_timeout_reconnect_then_safe_retry_closes_modal_and_refreshes_views() {
    use crate::{
        app::{App, ConnectionState, MailboxView},
        async_result::AsyncResult,
    };
    use mxr_core::{AccountId, Draft, DraftContent, DraftId, DraftIntent};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = mxr_client::SelectedDaemonTarget::new(
        mxr_client::TransportAddr::parse(&format!("tcp://{}", listener.local_addr().unwrap()))
            .unwrap(),
        None,
    );
    let (first_ping_tx, first_ping_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let mut tasks = Vec::new();
        let mut first_ping_tx = Some(first_ping_tx);
        for connection in 1..=3 {
            let (stream, _) = listener.accept().await.unwrap();
            let signal = if connection == 1 {
                first_ping_tx.take()
            } else {
                None
            };
            tasks.push(tokio::spawn(async move {
                let mut framed = Framed::new(stream, IpcCodec::new());
                accept_declaration(&mut framed).await;
                let mut signal = signal;
                let mut pings = 0;
                while let Some(Ok(message)) = framed.next().await {
                    let IpcPayload::Request(request) = message.payload else {
                        panic!("request")
                    };
                    if connection == 2 {
                        break;
                    }
                    let data = match request {
                        Request::GetStatus => status(),
                        Request::GetArchiveWorkspace => ResponseData::ArchiveWorkspace {
                            workspace: owner("original"),
                        },
                        Request::Ping => {
                            assert_eq!(message.expected_workspace, Some(owner("original")));
                            pings += 1;
                            if connection == 1 {
                                if let Some(signal) = signal.take() {
                                    signal.send(()).unwrap();
                                    continue;
                                }
                                break;
                            }
                            ResponseData::Pong
                        }
                        other => panic!("unexpected {other:?}"),
                    };
                    framed
                        .send(IpcMessage {
                            id: message.id,
                            expected_workspace: None,
                            source: ClientKind::Daemon,
                            payload: IpcPayload::Response(Response::Ok { data }),
                        })
                        .await
                        .unwrap();
                }
                pings
            }));
        }
        let mut pings = Vec::new();
        for task in tasks {
            pings.push(task.await.unwrap());
        }
        pings
    });
    let (result_tx, mut result_rx) = tokio::sync::mpsc::unbounded_channel();
    let worker = spawn_ipc_worker_for_session(
        DaemonSession {
            target,
            owner: Some(owner("original")),
        },
        result_tx,
    );
    let first_worker = worker.clone();
    let first = tokio::spawn(async move { ipc_call(&first_worker, Request::Ping).await });
    first_ping_rx.await.unwrap();
    tokio::time::pause();
    tokio::time::advance(crate::ipc::IPC_REQUEST_TIMEOUT + std::time::Duration::from_secs(1)).await;
    tokio::time::resume();
    assert!(first
        .await
        .unwrap()
        .unwrap_err()
        .to_string()
        .contains("may or may not have been applied"));

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("private-reply.md");
    std::fs::write(&path, "Original private text\n").unwrap();
    let mut app = App::new();
    app.compose.workspace_owner = Some(owner("original"));
    app.mailbox.mailbox_view = MailboxView::Reading;
    let now = chrono::Utc::now();
    app.pending_draft_edit_request = Some(Draft {
        revision: Some(7),
        id: DraftId::new(),
        account_id: AccountId::new(),
        from: None,
        reply_headers: None,
        intent: DraftIntent::New,
        to: vec![],
        cc: vec![],
        bcc: vec![],
        subject: "retained".into(),
        content: DraftContent::markdown("Original private text\n"),
        managed_attachments: None,
        attachments: vec![path.clone()],
        inline_assets: vec![],
        inline_calendar_reply: None,
        created_at: now,
        updated_at: now,
    });
    let private = serde_json::to_value(&app.pending_draft_edit_request).unwrap();
    while let Ok(result) = result_rx.try_recv() {
        if let AsyncResult::ConnectionState(state) = result {
            app.set_connection_state(state);
        }
    }
    assert!(matches!(
        app.connection_state,
        ConnectionState::Reconnecting { .. }
    ));
    app.tick_connection_state(std::time::Instant::now() + std::time::Duration::from_secs(6));
    assert!(app.modals.error.is_some());
    app.mailbox.pending_labels_refresh = false;
    app.mailbox.pending_all_envelopes_refresh = false;
    app.mailbox.pending_subscriptions_refresh = false;
    app.mailbox.pending_desk_refresh = false;
    app.mailbox.reading_page.pending_refresh = false;
    app.diagnostics.pending_status_refresh = false;
    assert!(matches!(
        tokio::time::timeout(
            std::time::Duration::from_secs(60),
            ipc_call(&worker, Request::Ping),
        )
        .await
        .unwrap()
        .unwrap(),
        Response::Ok {
            data: ResponseData::Pong
        }
    ));
    while let Ok(result) = result_rx.try_recv() {
        if let AsyncResult::ConnectionState(state) = result {
            app.set_connection_state(state);
        }
    }
    assert!(matches!(app.connection_state, ConnectionState::Connected));
    app.tick_connection_state(std::time::Instant::now() + std::time::Duration::from_secs(20));
    assert!(app.modals.error.is_none());
    assert!(
        app.mailbox.pending_labels_refresh
            && app.mailbox.pending_all_envelopes_refresh
            && app.mailbox.pending_subscriptions_refresh
            && app.mailbox.pending_desk_refresh
            && app.diagnostics.pending_status_refresh
    );
    assert!(app.mailbox.reading_page.pending_refresh);
    assert_eq!(
        serde_json::to_value(&app.pending_draft_edit_request).unwrap(),
        private
    );
    assert_eq!(app.compose.workspace_owner, Some(owner("original")));
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "Original private text\n"
    );
    drop(worker);
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(60), server)
            .await
            .unwrap()
            .unwrap(),
        vec![2, 0, 1]
    );
}

#[test]
fn changed_saved_selection_retires_idle_worker_and_blocks_old_mcp_target() {
    use crate::{app::ConnectionState, async_result::AsyncResult};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config");
    let socket = directory.path().join("saved.sock");
    temp_env::with_vars(
        [
            ("MXR_CONFIG_DIR", config.to_str()),
            ("MXR_DAEMON_ADDR", None),
            ("MXR_DAEMON_AUTOSTART", Some("off")),
        ],
        || {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let listener=tokio::net::UnixListener::bind(&socket).unwrap();
            let target=mxr_client::SelectedDaemonTarget::resolve(socket,||Ok(None)).unwrap();
            let connects=Arc::new(AtomicUsize::new(0));
            let effects=Arc::new(AtomicUsize::new(0));
            let server_connects=connects.clone();let server_effects=effects.clone();
            let (closed_tx,closed_rx)=tokio::sync::oneshot::channel();
            let server=tokio::spawn(async move {
                let (stream,_)=listener.accept().await.unwrap();
                server_connects.fetch_add(1,Ordering::SeqCst);
                let mut framed=Framed::new(stream,IpcCodec::new());
                accept_declaration(&mut framed).await;
                while let Some(Ok(message))=framed.next().await {
                    let IpcPayload::Request(request)=message.payload else {panic!("request")};
                    if !matches!(request,Request::GetStatus|Request::GetDaemonIdentity) {server_effects.fetch_add(1,Ordering::SeqCst);}
                    let response=serde_json::from_value(serde_json::json!({"kind":"Status","uptime_secs":0,"accounts":[],"total_messages":0,"protocol_version":mxr_protocol::IPC_PROTOCOL_VERSION,"daemon_version":env!("CARGO_PKG_VERSION"),"daemon_build_id":mxr_client::current_daemon_build_id()})).unwrap();
                    framed.send(IpcMessage{id:message.id,expected_workspace:None,source:ClientKind::Daemon,payload:IpcPayload::Response(Response::Ok{data:response})}).await.unwrap();
                }
                let _=closed_tx.send(());
                if tokio::time::timeout(std::time::Duration::from_millis(150),listener.accept()).await.is_ok(){server_connects.fetch_add(1,Ordering::SeqCst);}
            });
            let session=DaemonSession{target:target.clone(),owner:Some(owner("original"))};
            let (result_tx,mut results)=tokio::sync::mpsc::unbounded_channel();
            let worker=spawn_ipc_worker_for_session(session.clone(),result_tx);
            tokio::time::timeout(std::time::Duration::from_secs(60),async {
                while let Some(result)=results.recv().await {
                    if matches!(result,AsyncResult::ConnectionState(ConnectionState::Connected)){return}
                }
                panic!("worker did not connect");
            }).await.unwrap();
            mxr_config::connection_state::update(&mxr_config::connection_state::path(),Some(0),|state|{state.generation=1;Ok(())}).unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(60),async {
                while let Some(result)=results.recv().await {
                    if matches!(result,AsyncResult::ConnectionState(ConnectionState::SelectionChanged)){return}
                }
                panic!("worker did not retire changed selection");
            }).await.unwrap();
            closed_rx.await.unwrap();
            assert!(worker.is_closed());
            assert!(ipc_call(&worker,Request::Ping).await.is_err());
            assert!(crate::ipc::ipc_call_dedicated(&session,Request::Ping).await.unwrap_err().to_string().contains("Saved connection changed"));
            let mcp=tokio::time::timeout(std::time::Duration::from_secs(2),target.connect(ClientKind::Mcp)).await.unwrap();
            assert!(mcp.err().unwrap().to_string().contains("Saved connection changed"));
            server.await.unwrap();
            assert_eq!(connects.load(Ordering::SeqCst),1,"retired target must not open another connection");
            assert_eq!(effects.load(Ordering::SeqCst),0,"queued or dedicated work must not reach the previous owner");
        });
        },
    );
}

#[test]
fn idle_reconnect_stops_cleanly_when_saved_selection_generation_changes() {
    use crate::{
        app::{App, ConnectionState},
        async_result::AsyncResult,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config");
    let socket = directory.path().join("reconnect-retire.sock");
    temp_env::with_vars(
        [
            ("MXR_CONFIG_DIR", config.to_str()),
            ("MXR_DAEMON_ADDR", None),
            ("MXR_DAEMON_AUTOSTART", Some("off")),
        ],
        || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
                    let target =
                        mxr_client::SelectedDaemonTarget::resolve(socket, || Ok(None)).unwrap();
                    let connects = Arc::new(AtomicUsize::new(0));
                    let server_connects = connects.clone();
                    let (drop_tx, drop_rx) = tokio::sync::oneshot::channel::<()>();

                    let server = tokio::spawn(async move {
                        let (stream, _) = listener.accept().await.unwrap();
                        server_connects.fetch_add(1, Ordering::SeqCst);
                        let mut framed = Framed::new(stream, IpcCodec::new());
                        accept_declaration(&mut framed).await;
                        while let Some(Ok(message)) = framed.next().await {
                            let IpcPayload::Request(request) = message.payload else {
                                panic!("request")
                            };
                            let response = match request {
                                Request::GetStatus | Request::GetDaemonIdentity => {
                                    serde_json::from_value(serde_json::json!({
                                        "kind": "Status",
                                        "uptime_secs": 0,
                                        "accounts": [],
                                        "total_messages": 0,
                                        "protocol_version": mxr_protocol::IPC_PROTOCOL_VERSION,
                                        "daemon_version": env!("CARGO_PKG_VERSION"),
                                        "daemon_build_id": mxr_client::current_daemon_build_id(),
                                    }))
                                    .unwrap()
                                }
                                _ => break,
                            };
                            framed
                                .send(IpcMessage {
                                    id: message.id,
                                    expected_workspace: None,
                                    source: ClientKind::Daemon,
                                    payload: IpcPayload::Response(Response::Ok { data: response }),
                                })
                                .await
                                .unwrap();
                            if matches!(request, Request::GetStatus | Request::GetDaemonIdentity) {
                                break;
                            }
                        }
                        let _ = drop_rx.await;
                        drop(framed);
                        if tokio::time::timeout(
                            std::time::Duration::from_millis(250),
                            listener.accept(),
                        )
                        .await
                        .is_ok()
                        {
                            server_connects.fetch_add(1, Ordering::SeqCst);
                        }
                    });

                    let session = DaemonSession {
                        target,
                        owner: Some(owner("original")),
                    };
                    let (result_tx, mut results) = tokio::sync::mpsc::unbounded_channel();
                    let worker = spawn_ipc_worker_for_session(session, result_tx);

                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        while let Some(result) = results.recv().await {
                            if matches!(
                                result,
                                AsyncResult::ConnectionState(ConnectionState::Connected)
                            ) {
                                return;
                            }
                        }
                        panic!("worker did not connect");
                    })
                    .await
                    .unwrap();

                    mxr_config::connection_state::update(
                        &mxr_config::connection_state::path(),
                        Some(0),
                        |state| {
                            state.generation = 1;
                            Ok(())
                        },
                    )
                    .unwrap();
                    let _ = drop_tx.send(());

                    let mut saw_reconnecting_after_change = false;
                    let mut saw_selection_changed = false;
                    let mut app = App::new();
                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        while let Some(result) = results.recv().await {
                            if let AsyncResult::ConnectionState(state) = result {
                                if matches!(state, ConnectionState::Reconnecting { .. }) {
                                    saw_reconnecting_after_change = true;
                                }
                                if matches!(state, ConnectionState::SelectionChanged) {
                                    saw_selection_changed = true;
                                }
                                app.set_connection_state(state);
                                if saw_selection_changed {
                                    break;
                                }
                            }
                        }
                    })
                    .await
                    .unwrap();

                    assert!(saw_selection_changed);
                    assert!(!saw_reconnecting_after_change);
                    assert!(worker.is_closed());
                    assert!(matches!(
                        app.connection_state,
                        ConnectionState::SelectionChanged
                    ));
                    assert!(app
                        .modals
                        .error
                        .as_ref()
                        .is_some_and(|modal| modal.detail.contains("Saved connection changed")));
                    app.request_connection_retry();
                    assert!(!app.pending_connection_retry);
                    server.await.unwrap();
                    assert_eq!(connects.load(Ordering::SeqCst), 1);
                });
        },
    );
}

#[test]
fn background_reconnect_loop_terminates_when_selection_generation_changes() {
    use crate::{app::ConnectionState, async_result::AsyncResult};

    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config");
    let socket = directory.path().join("offline.sock");
    temp_env::with_vars(
        [
            ("MXR_CONFIG_DIR", config.to_str()),
            ("MXR_DAEMON_ADDR", None),
            ("MXR_DAEMON_AUTOSTART", Some("off")),
        ],
        || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let target =
                        mxr_client::SelectedDaemonTarget::resolve(socket, || Ok(None)).unwrap();
                    let session = DaemonSession {
                        target,
                        owner: Some(owner("original")),
                    };
                    let (result_tx, mut results) = tokio::sync::mpsc::unbounded_channel();
                    let worker = spawn_ipc_worker_for_session(session, result_tx);

                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        while let Some(result) = results.recv().await {
                            if matches!(
                                result,
                                AsyncResult::ConnectionState(ConnectionState::Reconnecting { .. })
                            ) {
                                return;
                            }
                        }
                        panic!("worker did not enter reconnecting state");
                    })
                    .await
                    .unwrap();

                    mxr_config::connection_state::update(
                        &mxr_config::connection_state::path(),
                        Some(0),
                        |state| {
                            state.generation = 1;
                            Ok(())
                        },
                    )
                    .unwrap();

                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        while let Some(result) = results.recv().await {
                            if matches!(
                                result,
                                AsyncResult::ConnectionState(ConnectionState::SelectionChanged)
                            ) {
                                return;
                            }
                        }
                        panic!("worker did not retire on generation change");
                    })
                    .await
                    .unwrap();

                    assert!(worker.is_closed());
                });
        },
    );
}

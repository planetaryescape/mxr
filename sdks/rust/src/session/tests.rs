#![expect(clippy::panic, reason = "tests assert directly on fixtures")]

use super::*;
use crate::types::{AccountId, DraftId};
use futures::{SinkExt, StreamExt};
use mxr_protocol::{
    IpcCodec, IpcErrorKind, IpcMessage, IpcPayload, Request, Response, ResponseData,
    IPC_PROTOCOL_VERSION, MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, UnixListener};
use tokio_util::codec::Framed;

const LIMIT: Duration = Duration::from_secs(60);

async fn soon<T>(work: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(LIMIT, work)
        .await
        .expect("finishes in time")
}

fn workspace(name: &str) -> ArchiveWorkspaceData {
    ArchiveWorkspaceData {
        workspace_id: name.into(),
        recovery_generation: "original-generation".into(),
    }
}

fn status(protocol_version: u32, build: &str) -> ResponseData {
    serde_json::from_value(serde_json::json!({
        "kind": "Status",
        "uptime_secs": 0,
        "accounts": [],
        "total_messages": 1,
        "workspace_owner_supported": true,
        "archive_recovery_supported": true,
        "protocol_version": protocol_version,
        "daemon_version": env!("CARGO_PKG_VERSION"),
        "daemon_build_id": build,
    }))
    .expect("status")
}

/// The daemon side of one connection.
struct Peer<S> {
    frames: Framed<S, IpcCodec>,
    workspace: ArchiveWorkspaceData,
    status: ResponseData,
}

struct Asked {
    id: u64,
    expected_workspace: Option<ArchiveWorkspaceData>,
    request: Request,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Peer<S> {
    async fn greet(stream: S, workspace: ArchiveWorkspaceData) -> Self {
        let mut peer = Self {
            frames: Framed::new(stream, IpcCodec::new()),
            workspace,
            status: status(IPC_PROTOCOL_VERSION, "another-build"),
        };
        let declared = peer.read().await.expect("declaration");
        assert!(
            matches!(declared.request, Request::DeclareClient { protocol_version, .. }
                if protocol_version == IPC_PROTOCOL_VERSION)
        );
        peer.answer(declared.id, ResponseData::Ack).await;
        peer
    }

    async fn read(&mut self) -> Option<Asked> {
        let message = self.frames.next().await?.ok()?;
        let IpcPayload::Request(request) = message.payload else {
            panic!("a client sends only requests")
        };
        Some(Asked {
            id: message.id,
            expected_workspace: message.expected_workspace,
            request,
        })
    }

    /// The next request that is not part of connecting.
    async fn next(&mut self) -> Option<Asked> {
        loop {
            let asked = self.read().await?;
            let answer = match asked.request {
                Request::GetStatus | Request::GetDaemonIdentity => self.status.clone(),
                Request::GetArchiveWorkspace => ResponseData::ArchiveWorkspace {
                    workspace: self.workspace.clone(),
                },
                Request::GetRemoteReady => {
                    self.respond(
                        asked.id,
                        Response::error_kinded(
                            "Remote readiness requires authenticated admission",
                            IpcErrorKind::Auth,
                        ),
                    )
                    .await;
                    continue;
                }
                _ => return Some(asked),
            };
            self.answer(asked.id, answer).await;
        }
    }

    async fn answer(&mut self, id: u64, data: ResponseData) {
        self.respond(id, Response::Ok { data }).await;
    }

    async fn respond(&mut self, id: u64, response: Response) {
        self.send(id, IpcPayload::Response(response)).await;
    }

    async fn send(&mut self, id: u64, payload: IpcPayload) {
        let _ = self
            .frames
            .send(IpcMessage {
                id,
                expected_workspace: None,
                source: ClientKind::Daemon,
                payload,
            })
            .await;
    }
}

async fn tcp() -> (TcpListener, SelectedDaemonTarget) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
    let address = listener.local_addr().expect("address");
    let target = SelectedDaemonTarget::new(crate::TransportAddr::Tcp(address), None);
    (listener, target)
}

async fn accept(listener: &TcpListener, name: &str) -> Peer<tokio::net::TcpStream> {
    let (stream, _) = listener.accept().await.expect("a client connects");
    Peer::greet(stream, workspace(name)).await
}

/// Records every connection state a session reports.
fn recorded(builder: Builder) -> (Builder, mpsc::UnboundedReceiver<ConnectionState>) {
    let (sender, states) = mpsc::unbounded_channel();
    let builder = builder.on_event(move |event| {
        if let Event::Connection(state) = event {
            let _ = sender.send(state);
        }
    });
    (builder, states)
}

async fn until(
    states: &mut mpsc::UnboundedReceiver<ConnectionState>,
    wanted: fn(&ConnectionState) -> bool,
) -> Vec<ConnectionState> {
    let mut seen = Vec::new();
    soon(async {
        while let Some(state) = states.recv().await {
            let found = wanted(&state);
            seen.push(state);
            if found {
                return;
            }
        }
        panic!("the session ended first: {seen:?}");
    })
    .await;
    seen
}

/// Runs a test with its own configuration directory.
fn with_config(
    config: &Path,
    extra: &[(&str, Option<&str>)],
    test: impl std::future::Future<Output = ()>,
) {
    let config = config.to_str().expect("UTF-8 path").to_owned();
    let mut vars = vec![
        ("MXR_CONFIG_DIR", Some(config.as_str())),
        ("MXR_DAEMON_ADDR", None),
        ("MXR_DAEMON_AUTOSTART", None),
    ];
    vars.retain(|(name, _)| extra.iter().all(|(other, _)| other != name));
    vars.extend_from_slice(extra);
    temp_env::with_vars(vars, || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(test);
    });
}

fn change_selection() {
    mxr_config::connection_state::update(&mxr_config::connection_state::path(), Some(0), |state| {
        state.generation = 1;
        Ok(())
    })
    .expect("change the saved connection");
}

fn draft(attachments: Vec<PathBuf>) -> Draft {
    serde_json::from_value(serde_json::json!({
        "id": DraftId::new(),
        "account_id": AccountId::new(),
        "revision": null,
        "intent": "new",
        "to": [],
        "cc": [],
        "bcc": [],
        "subject": "preview",
        "body_markdown": "synthetic",
        "attachments": attachments,
        "managed_attachments": [],
        "inline_assets": [],
        "created_at": chrono::Utc::now(),
        "updated_at": chrono::Utc::now(),
    }))
    .expect("draft")
}

#[tokio::test]
async fn a_call_runs_in_the_sessions_workspace_or_the_one_it_is_bound_to() {
    let (listener, target) = tcp().await;
    let server = tokio::spawn(async move {
        let mut peer = accept(&listener, "original").await;
        let first = peer.next().await.expect("the session's call");
        assert_eq!(first.expected_workspace, Some(workspace("original")));
        peer.answer(first.id, ResponseData::Pong).await;
        assert!(
            peer.next().await.is_none(),
            "the bound call must not be sent"
        );
    });
    let mxr = Mxr::builder()
        .daemon(target)
        .connect()
        .await
        .expect("connect");
    assert_eq!(mxr.workspace(), Some(workspace("original")));
    soon(mxr.call(ops::Ping)).await.expect("ping");

    let bound = mxr.for_workspace(workspace("another"));
    let error = soon(bound.call(ops::Ping))
        .await
        .expect_err("wrong mailbox");
    assert!(
        error
            .to_string()
            .contains("workspace or recovery generation changed"),
        "{error}"
    );
    drop((mxr, bound));
    soon(server).await.expect("server");
}

#[tokio::test]
async fn events_arrive_while_no_call_runs() {
    let (listener, target) = tcp().await;
    let (go, ready) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let mut peer = accept(&listener, "original").await;
        let asked = peer.next().await.expect("ping");
        peer.answer(asked.id, ResponseData::Pong).await;
        ready.await.expect("the app listens");
        peer.send(
            0,
            IpcPayload::Event(DaemonEvent::SyncCompleted {
                account_id: AccountId::new(),
                messages_synced: 7,
            }),
        )
        .await;
        peer.next().await;
    });
    let mxr = Mxr::builder()
        .daemon(target)
        .connect()
        .await
        .expect("connect");
    soon(mxr.call(ops::Ping)).await.expect("ping");
    let mut events = mxr.events();
    go.send(()).expect("server waits");
    let event = soon(events.next()).await.expect("an event");
    assert!(
        matches!(&event, Event::Daemon(event)
            if matches!(**event, DaemonEvent::SyncCompleted { messages_synced: 7, .. })),
        "{event:?}"
    );
    drop(mxr);
    assert!(soon(events.next()).await.is_none(), "the session ended");
    soon(server).await.expect("server");
}

#[tokio::test]
async fn a_reviewed_draft_attachment_survives_a_reconnect() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("reviewed.bin");
    std::fs::write(&path, b"reviewed bytes").expect("write");
    let draft = draft(vec![path.clone()]);
    let (listener, target) = tcp().await;
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let mut peer = accept(&listener, "original").await;
            let asked = peer.next().await.expect("safety check");
            let Request::CheckDraftSafety { draft, .. } = asked.request else {
                panic!("unexpected {:?}", asked.request)
            };
            assert_eq!(draft.attachments.len(), 1);
            let report = serde_json::from_value(serde_json::json!({
                "allowed": true, "issues": [], "verdict": "safe",
            }))
            .expect("report");
            peer.answer(asked.id, ResponseData::DraftSafetyReportResponse { report })
                .await;
        }
    });
    let (builder, mut states) = recorded(Mxr::builder().daemon(target));
    let mxr = builder.connect().await.expect("connect");
    let check = || ops::CheckDraftSafety {
        draft: draft.clone(),
        context: Default::default(),
    };
    until(&mut states, |state| {
        matches!(state, ConnectionState::Connected)
    })
    .await;
    soon(mxr.call(check())).await.expect("first check");
    until(&mut states, |state| {
        matches!(state, ConnectionState::Connected)
    })
    .await;
    std::fs::write(&path, b"changed bytes").expect("rewrite");
    soon(mxr.call(check())).await.expect("second check");
    drop(mxr);
    soon(server).await.expect("server");
}

#[tokio::test]
async fn a_repeated_read_refuses_a_replaced_workspace() {
    let (listener, target) = tcp().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener, "original").await;
        let asked = first.next().await.expect("ping");
        assert!(matches!(asked.request, Request::Ping));
        drop(first);
        let mut second = accept(&listener, "replacement").await;
        assert!(second.next().await.is_none(), "the ping must not reach it");
    });
    let mxr = Mxr::builder()
        .daemon(target)
        .connect()
        .await
        .expect("connect");
    let error = soon(mxr.call(ops::Ping))
        .await
        .expect_err("another mailbox");
    assert!(
        error
            .to_string()
            .contains("workspace or recovery generation changed"),
        "{error}"
    );
    drop(mxr);
    soon(server).await.expect("server");
}

#[tokio::test]
async fn a_change_is_not_repeated_after_the_connection_is_lost() {
    let (listener, target) = tcp().await;
    let changes = Arc::new(AtomicUsize::new(0));
    let seen = changes.clone();
    let server = tokio::spawn(async move {
        for connection in 0..2 {
            let mut peer = accept(&listener, "original").await;
            while let Some(asked) = peer.next().await {
                if matches!(asked.request, Request::Mutation { .. }) {
                    seen.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(connection, 0);
                    break;
                }
                peer.answer(asked.id, ResponseData::Pong).await;
            }
        }
    });
    let mxr = Mxr::builder()
        .daemon(target)
        .connect()
        .await
        .expect("connect");
    let error = soon(mxr.call(ops::Mutation::new(MutationCommand::Star {
        message_ids: vec![MessageId::new()],
        starred: true,
    })))
    .await
    .expect_err("the connection closed");
    assert!(matches!(error, Error::Disconnected { .. }), "{error:?}");
    soon(mxr.call(ops::Ping))
        .await
        .expect("the session recovers");
    drop(mxr);
    soon(server).await.expect("server");
    assert_eq!(changes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_timed_out_session_recovers_and_uses_the_new_connection() {
    let (listener, target) = tcp().await;
    let server = tokio::spawn(async move {
        let mut stuck = accept(&listener, "original").await;
        assert!(stuck.next().await.is_some());
        let mut refused = accept(&listener, "original").await;
        assert!(refused.read().await.is_some());
        drop(refused);
        let mut healthy = accept(&listener, "original").await;
        let asked = healthy.next().await.expect("second ping");
        assert_eq!(asked.expected_workspace, Some(workspace("original")));
        healthy.answer(asked.id, ResponseData::Pong).await;
        assert!(
            stuck.next().await.is_none(),
            "nothing more on the stuck one"
        );
    });
    let (builder, mut states) = recorded(
        Mxr::builder()
            .daemon(target)
            .timeout(Some(Duration::from_millis(300))),
    );
    let mxr = builder.connect().await.expect("connect");
    until(&mut states, |state| {
        matches!(state, ConnectionState::Connected)
    })
    .await;
    let error = soon(mxr.call(ops::Ping)).await.expect_err("no answer");
    assert!(matches!(error, Error::Timeout { .. }), "{error:?}");
    assert!(error
        .to_string()
        .contains("may or may not have been applied"));
    soon(mxr.call(ops::Ping)).await.expect("ping");
    let seen = until(&mut states, |state| {
        matches!(state, ConnectionState::Connected)
    })
    .await;
    assert!(matches!(seen[0], ConnectionState::Reconnecting { .. }));
    drop(mxr);
    soon(server).await.expect("server");
}

#[tokio::test]
async fn one_outage_keeps_its_start_time_and_reports_each_real_cause() {
    let (listener, target) = tcp().await;
    let server = tokio::spawn(async move {
        let mut peer = accept(&listener, "original").await;
        let asked = peer.next().await.expect("ping");
        peer.answer(asked.id, ResponseData::Pong).await;
    });
    let (builder, mut states) = recorded(Mxr::builder().daemon(target));
    let mxr = builder.connect().await.expect("connect");
    soon(mxr.call(ops::Ping)).await.expect("ping");
    soon(server).await.expect("server");
    let mut outage = Vec::new();
    while outage.len() < 3 {
        if let Some(ConnectionState::Reconnecting { since, reason }) = soon(states.recv()).await {
            outage.push((since, reason));
        }
    }
    assert!(outage.iter().all(|(since, _)| *since == outage[0].0));
    assert_eq!(outage[0].1, "connection closed");
    assert!(outage[1..]
        .iter()
        .all(|(_, reason)| reason != "connection closed"));
    drop(mxr);
}

#[test]
fn a_changed_selection_ends_an_idle_session_and_blocks_its_target() {
    let directory = tempfile::tempdir().expect("tempdir");
    let socket = directory.path().join("saved.sock");
    let config = directory.path().join("config");
    with_config(&config, &[("MXR_DAEMON_AUTOSTART", Some("off"))], async {
        let listener = UnixListener::bind(&socket).expect("listen");
        let target = SelectedDaemonTarget::resolve(socket, || Ok(None)).expect("target");
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("a client");
            let mut peer = Peer::greet(stream, workspace("original")).await;
            peer.status = status(
                IPC_PROTOCOL_VERSION,
                &crate::connection::current_daemon_build_id(),
            );
            assert!(peer.next().await.is_none(), "no work reaches the old owner");
            let again = tokio::time::timeout(Duration::from_millis(250), listener.accept()).await;
            assert!(again.is_err(), "a retired target opens no connection");
        });
        let (builder, mut states) = recorded(
            Mxr::builder()
                .daemon(target.clone())
                .launch(Launch::ThisProgram),
        );
        let mxr = builder.connect().await.expect("connect");
        until(&mut states, |state| {
            matches!(state, ConnectionState::Connected)
        })
        .await;
        change_selection();
        let seen = until(&mut states, |state| {
            matches!(state, ConnectionState::SelectionChanged)
        })
        .await;
        assert_eq!(seen.len(), 1, "it must not try to reconnect: {seen:?}");
        assert!(mxr.call(ops::Ping).await.is_err());
        let dedicated = mxr.call_dedicated(ops::Ping).await;
        assert!(
            matches!(dedicated, Err(Error::SelectionChanged)),
            "{dedicated:?}"
        );
        let other = soon(target.connect(ClientKind::Mcp)).await;
        assert!(matches!(other, Err(ClientError::SelectionChanged)));
        soon(server).await.expect("server");
    });
}

#[test]
fn a_changed_selection_ends_a_session_that_is_still_connecting() {
    let directory = tempfile::tempdir().expect("tempdir");
    let socket = directory.path().join("offline.sock");
    let config = directory.path().join("config");
    with_config(&config, &[("MXR_DAEMON_AUTOSTART", Some("off"))], async {
        let target = SelectedDaemonTarget::resolve(socket, || Ok(None)).expect("target");
        let (builder, mut states) = recorded(Mxr::builder().daemon(target));
        let mxr = builder.open().expect("open");
        until(&mut states, |state| {
            matches!(state, ConnectionState::Reconnecting { .. })
        })
        .await;
        change_selection();
        until(&mut states, |state| {
            matches!(state, ConnectionState::SelectionChanged)
        })
        .await;
        assert!(mxr.call(ops::Ping).await.is_err());
    });
}

#[test]
fn a_host_the_user_stopped_is_not_started() {
    let directory = tempfile::tempdir().expect("tempdir");
    let state = directory.path().join("hosting.json");
    let original = r#"{"version":1,"daemon_enabled":false}"#;
    std::fs::write(&state, original).expect("write");
    with_config(directory.path(), &[], async {
        let error = soon(
            Mxr::builder()
                .daemon(directory.path().join("absent.sock"))
                .launch(Launch::ThisProgram)
                .connect(),
        )
        .await
        .err()
        .expect("nothing to connect to");
        assert!(matches!(error, Error::Unavailable { .. }), "{error:?}");
        assert!(error.to_string().contains("explicitly stopped"), "{error}");
        assert_eq!(std::fs::read_to_string(&state).expect("read"), original);
    });
}

#[test]
fn an_app_starts_only_the_daemon_program_it_names() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("tempdir");
    let socket = directory.path().join("absent.sock");
    let program = directory.path().join("fake-mxr");
    let started = directory.path().join("started");
    std::fs::write(
        &program,
        format!(
            "#!/bin/sh\necho \"$1 $MXR_SOCKET_PATH\" > {}.part\nmv {0}.part {0}\n",
            started.display()
        ),
    )
    .expect("write");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    with_config(directory.path(), &[], async {
        let error = Mxr::builder()
            .daemon(socket.clone())
            .connect()
            .await
            .err()
            .expect("no daemon");
        assert!(matches!(error, Error::Unavailable { .. }), "{error:?}");
        assert!(!started.exists(), "by default an app starts nothing");

        tokio::time::pause();
        let error = Mxr::builder()
            .daemon(socket.clone())
            .launch(Launch::Program(program.clone()))
            .connect()
            .await
            .err()
            .expect("the fake daemon never listens");
        assert!(
            error.to_string().contains("did not become ready"),
            "{error}"
        );
        let deadline = std::time::Instant::now() + LIMIT;
        while !started.exists() {
            assert!(std::time::Instant::now() < deadline, "it was not started");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read_to_string(&started).expect("read"),
            format!("daemon {}\n", socket.display())
        );
    });
}

#[tokio::test]
async fn an_app_accepts_every_compatible_protocol_and_mxr_only_its_own() {
    async fn connect(protocol: u32, launch: Launch) -> Result<Mxr, Error> {
        let (listener, target) = tcp().await;
        tokio::spawn(async move {
            let mut peer = accept(&listener, "original").await;
            peer.status = status(protocol, "another-build");
            while peer.next().await.is_some() {}
        });
        soon(Mxr::builder().daemon(target).launch(launch).connect()).await
    }
    let oldest = MIN_COMPATIBLE_IPC_PROTOCOL_VERSION;
    assert!(connect(IPC_PROTOCOL_VERSION, Launch::Never).await.is_ok());
    assert!(connect(oldest, Launch::Never).await.is_ok());
    assert!(connect(oldest - 1, Launch::Never).await.is_err());
    assert!(connect(IPC_PROTOCOL_VERSION, Launch::ThisProgram)
        .await
        .is_ok());
    assert!(connect(oldest, Launch::ThisProgram).await.is_err());
}

#[test]
fn only_a_read_may_run_twice() {
    let repeat = |command: Command| worker::may_repeat(&Work::Command(Box::new(command)));
    assert!(repeat(ops::Ping.into()));
    assert!(repeat(ops::GetStatus.into()));
    assert!(repeat(ops::Search::new("is:unread").into()));
    assert!(!repeat(
        ops::Mutation::new(MutationCommand::Archive {
            message_ids: vec![]
        })
        .into()
    ));
    assert!(!repeat(ops::SaveDraft::new(draft(vec![])).into()));
    assert!(!repeat(ops::SyncNow::new().into()));
}

#[tokio::test]
async fn a_daemon_without_mailbox_counts_answers_unsupported_and_the_session_goes_on() {
    let (listener, target) = tcp().await;
    let server = tokio::spawn(async move {
        let mut old = accept(&listener, "original").await;
        let asked = old.next().await.expect("counts");
        assert!(matches!(asked.request, Request::SystemMailboxCounts { .. }));
        drop(old);
        let mut again = accept(&listener, "original").await;
        let asked = again.next().await.expect("ping");
        assert!(matches!(asked.request, Request::Ping));
        again.answer(asked.id, ResponseData::Pong).await;
        assert!(again.next().await.is_none(), "the counts are asked once");
    });
    let mxr = Mxr::builder()
        .daemon(target)
        .connect()
        .await
        .expect("connect");
    let counts = || mxr.call(ops::SystemMailboxCounts::new());
    let unsupported = |error: &Error| {
        matches!(
            error,
            Error::Daemon {
                kind: IpcErrorKind::Unsupported,
                ..
            }
        )
    };
    assert!(unsupported(&soon(counts()).await.expect_err("too old")));
    soon(mxr.call(ops::Ping)).await.expect("ping");
    assert!(unsupported(&soon(counts()).await.expect_err("too old")));
    drop(mxr);
    soon(server).await.expect("server");
}

#[tokio::test]
async fn read_concurrency_runs_safe_reads_in_parallel_and_recovers_dropped_pooled_socket() {
    let (listener, target) = tcp().await;
    let both_arrived = Arc::new(tokio::sync::Barrier::new(2));
    let barrier = both_arrived.clone();
    let (done_tx, mut done_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let mut primary = accept(&listener, "original").await;
        let mut tasks = vec![tokio::spawn(async move {
            while let Some(asked) = primary.next().await {
                if matches!(asked.request, Request::Ping) {
                    primary.answer(asked.id, ResponseData::Pong).await;
                }
            }
        })];
        let mut slot = 0usize;
        loop {
            let accepted = tokio::select! {
                _ = &mut done_rx => break,
                res = listener.accept() => match res {
                    Ok((stream, _)) => stream,
                    Err(_) => break,
                },
            };
            let current_slot = slot;
            slot += 1;
            let barrier = barrier.clone();
            tasks.push(tokio::spawn(async move {
                let mut peer = Peer::greet(accepted, workspace("original")).await;
                if current_slot < 2 {
                    let first = peer.next().await.expect("first parallel read");
                    assert!(matches!(first.request, Request::Ping));
                    barrier.wait().await;
                    peer.answer(first.id, ResponseData::Pong).await;
                    if current_slot == 0 {
                        if let Some(second) = peer.next().await {
                            assert!(matches!(second.request, Request::Ping));
                            drop(peer);
                        }
                        return;
                    }
                }
                while let Some(asked) = peer.next().await {
                    if matches!(asked.request, Request::Ping) {
                        peer.answer(asked.id, ResponseData::Pong).await;
                    }
                }
            }));
        }
        for task in tasks {
            task.abort();
        }
    });

    let mxr = Mxr::builder()
        .daemon(target)
        .read_concurrency(2)
        .connect()
        .await
        .expect("connect");

    let (a, b) = soon(async { tokio::join!(mxr.call(ops::Ping), mxr.call(ops::Ping)) }).await;
    a.expect("first concurrent read");
    b.expect("second concurrent read");

    for _ in 0..4 {
        soon(mxr.call(ops::Ping))
            .await
            .expect("recovers even when a pooled connection drops");
    }

    let _ = done_tx.send(());
    drop(mxr);
    soon(server).await.expect("server");
}

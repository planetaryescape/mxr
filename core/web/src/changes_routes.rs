use crate::{auth::BridgeError, map_bridge_error, remote_browser, AppState};
use axum::{
    body::{Body, Bytes},
    extract::{Query, State},
    http::{header, HeaderMap, HeaderName, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use futures::stream;
use mxr_protocol::{
    ClientKind, DaemonEvent, IpcPayload, Request, ResponseData, SequencedDaemonEvent,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::convert::Infallible;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;

const SSE_CHANNEL_CAPACITY: usize = 256;
const SSE_PING: Bytes = Bytes::from_static(b": ping\n\n");
const REPLAY_PAGE_LIMIT: u32 = 256;
const MAX_REPLAY_PAGES: usize = 16;
const REMOTE_AUTH_CHECK_INTERVAL: Duration = Duration::from_secs(2);
pub(crate) const DEFAULT_SSE_HEARTBEAT: Duration = Duration::from_secs(25);

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ChangesQuery {
    pub since: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub(crate) struct ChangesResponse {
    pub cursor: String,
    pub boot_id: String,
    pub events: Vec<SequencedDaemonEvent>,
    pub reset_required: bool,
    pub has_more: bool,
}

pub(crate) async fn changes(
    State(state): State<AppState>,
    Query(query): Query<ChangesQuery>,
) -> Result<Json<ChangesResponse>, BridgeError> {
    let mut connection = remote_browser::connect(&state.config.socket_path, ClientKind::Web)
        .await
        .map_err(map_bridge_error)?;
    let response = fetch_event_changes(
        &mut connection,
        clean_cursor(query.since.as_deref()),
        query.limit,
    )
    .await?;
    Ok(Json(sanitize_changes(response)))
}

pub(crate) async fn events_stream(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ChangesQuery>,
) -> Result<Response, BridgeError> {
    let initial_since = extract_since(&headers, query.since.as_deref());
    let stream_connection = remote_browser::connect(&state.config.socket_path, ClientKind::Web)
        .await
        .map_err(map_bridge_error)?;
    let proof = remote_browser::proof();
    let socket_path = state.config.socket_path.clone();
    let heartbeat_interval = state.sse_heartbeat;
    let (tx, rx) = mpsc::channel::<Bytes>(SSE_CHANNEL_CAPACITY);

    tokio::spawn(remote_browser::with_proof(proof, async move {
        run_sse_stream(
            socket_path,
            stream_connection,
            initial_since,
            heartbeat_interval,
            tx,
        )
        .await;
    }));

    let body_stream = stream::unfold(rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|chunk| (Ok::<Bytes, Infallible>(chunk), rx))
    });

    let mut response = Body::from_stream(body_stream).into_response();
    let response_headers = response.headers_mut();
    response_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    response_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store"),
    );
    response_headers.insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    Ok(response)
}

enum DrainOutcome {
    Updated,
    Unsupported,
    Disconnected,
}

async fn run_sse_stream(
    socket_path: PathBuf,
    mut stream_connection: mxr_sdk::IpcConnection,
    initial_since: Option<String>,
    heartbeat_interval: Duration,
    tx: mpsc::Sender<Bytes>,
) {
    if tx.send(SSE_PING).await.is_err() {
        return;
    }
    let mut poll_connection = remote_browser::connect(&socket_path, ClientKind::Web)
        .await
        .ok();
    let mut current_cursor: Option<String> = None;
    let mut changes_supported = false;

    if let Some(conn) = poll_connection.as_mut() {
        match drain_changes(conn, initial_since.clone(), &mut current_cursor, &tx).await {
            DrainOutcome::Updated => {
                changes_supported = true;
            }
            DrainOutcome::Unsupported => {
                poll_connection = None;
                if initial_since.is_some() {
                    let frame = format_reset_sse_frame("", "cannot_calculate_changes");
                    if tx.send(Bytes::from(frame)).await.is_err() {
                        return;
                    }
                }
            }
            DrainOutcome::Disconnected => return,
        }
    }

    let mut auth_check = tokio::time::interval_at(
        Instant::now() + REMOTE_AUTH_CHECK_INTERVAL,
        REMOTE_AUTH_CHECK_INTERVAL,
    );
    let mut heartbeat =
        tokio::time::interval_at(Instant::now() + heartbeat_interval, heartbeat_interval);

    loop {
        tokio::select! {
            _ = auth_check.tick(), if remote_browser::proof().is_some() => {
                if !remote_browser::validate_current().await {
                    break;
                }
            }
            _ = heartbeat.tick() => {
                if tx.send(SSE_PING).await.is_err() {
                    break;
                }
            }
            event = stream_connection.next_event() => {
                let Ok(message) = event else {
                    break;
                };
                let IpcPayload::Event(event) = message.payload else {
                    continue;
                };
                let is_stopping = matches!(event, DaemonEvent::ServerStopping { .. });
                if !is_stopping && !remote_browser::validate_current().await {
                    break;
                }
                if is_stopping || !changes_supported {
                    if !emit_direct_event(event, &tx).await {
                        break;
                    }
                    continue;
                }
                let Some(conn) = poll_connection.as_mut() else {
                    if !emit_direct_event(event, &tx).await {
                        break;
                    }
                    continue;
                };
                match drain_changes(conn, current_cursor.clone(), &mut current_cursor, &tx).await {
                    DrainOutcome::Updated => {}
                    DrainOutcome::Unsupported => {
                        changes_supported = false;
                        poll_connection = None;
                        if !emit_direct_event(event, &tx).await {
                            break;
                        }
                    }
                    DrainOutcome::Disconnected => break,
                }
            }
        }
    }
}

async fn emit_direct_event(event: DaemonEvent, tx: &mpsc::Sender<Bytes>) -> bool {
    if remote_browser::session_id()
        .is_some_and(|parent| !remote_browser::event_visible(&parent, &event))
    {
        return true;
    }
    let event = if remote_browser::proof().is_some() {
        remote_browser::public_event(event)
    } else {
        event
    };
    let Ok(payload) = serde_json::to_string(&event) else {
        return false;
    };
    let frame = format_daemon_sse_frame(None, &payload);
    tx.send(Bytes::from(frame)).await.is_ok()
}

async fn drain_changes(
    connection: &mut mxr_sdk::IpcConnection,
    initial_since: Option<String>,
    current_cursor: &mut Option<String>,
    tx: &mpsc::Sender<Bytes>,
) -> DrainOutcome {
    let mut cursor_arg = initial_since;
    for page in 0..MAX_REPLAY_PAGES {
        let result =
            fetch_event_changes(connection, cursor_arg.clone(), Some(REPLAY_PAGE_LIMIT)).await;
        let response = match result {
            Ok(response) => sanitize_changes(response),
            Err(_) => return DrainOutcome::Unsupported,
        };

        *current_cursor = Some(response.cursor.clone());

        if response.reset_required {
            let frame = format_reset_sse_frame(&response.cursor, "cannot_calculate_changes");
            return if tx.send(Bytes::from(frame)).await.is_ok() {
                DrainOutcome::Updated
            } else {
                DrainOutcome::Disconnected
            };
        }

        for entry in &response.events {
            let Ok(payload) = serde_json::to_string(&entry.event) else {
                return DrainOutcome::Disconnected;
            };
            let frame = format_daemon_sse_frame(Some(&entry.cursor), &payload);
            if tx.send(Bytes::from(frame)).await.is_err() {
                return DrainOutcome::Disconnected;
            }
        }

        if !response.has_more || response.events.is_empty() {
            return DrainOutcome::Updated;
        }
        if page + 1 >= MAX_REPLAY_PAGES {
            let frame = format_reset_sse_frame(&response.cursor, "cannot_calculate_changes");
            return if tx.send(Bytes::from(frame)).await.is_ok() {
                DrainOutcome::Updated
            } else {
                DrainOutcome::Disconnected
            };
        }
        cursor_arg = Some(response.cursor);
    }
    DrainOutcome::Updated
}

async fn fetch_event_changes(
    connection: &mut mxr_sdk::IpcConnection,
    since: Option<String>,
    limit: Option<u32>,
) -> Result<ChangesResponse, BridgeError> {
    match connection
        .request(Request::GetEventChanges { since, limit })
        .await
        .map_err(map_bridge_error)?
    {
        ResponseData::EventChanges {
            cursor,
            boot_id,
            events,
            reset_required,
            has_more,
        } => Ok(ChangesResponse {
            cursor,
            boot_id,
            events,
            reset_required,
            has_more,
        }),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

fn sanitize_changes(mut response: ChangesResponse) -> ChangesResponse {
    if let Some(parent) = remote_browser::session_id() {
        response
            .events
            .retain(|entry| remote_browser::event_visible(&parent, &entry.event));
    }
    if remote_browser::proof().is_some() {
        for entry in &mut response.events {
            entry.event = remote_browser::public_event(entry.event.clone());
        }
    }
    response
}

fn clean_cursor(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn extract_since(headers: &HeaderMap, query_since: Option<&str>) -> Option<String> {
    clean_cursor(
        headers
            .get("last-event-id")
            .and_then(|value| value.to_str().ok()),
    )
    .or_else(|| clean_cursor(query_since))
}

fn format_daemon_sse_frame(cursor_id: Option<&str>, payload: &str) -> String {
    match cursor_id {
        Some(id) if !id.is_empty() => format!("id: {id}\nevent: daemon\ndata: {payload}\n\n"),
        _ => format!("event: daemon\ndata: {payload}\n\n"),
    }
}

fn format_reset_sse_frame(cursor: &str, reason: &str) -> String {
    let payload = json!({
        "cursor": cursor,
        "reason": reason,
    })
    .to_string();
    if cursor.is_empty() {
        format!("event: reset\ndata: {payload}\n\n")
    } else {
        format!("event: reset\nid: {cursor}\ndata: {payload}\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_stream::read_stream_until;
    use futures::{SinkExt, StreamExt};
    use mxr_core::AccountId;
    use mxr_protocol::{
        ArchiveWorkspaceData, IpcCodec, IpcMessage, Response as IpcResponse, IPC_PROTOCOL_VERSION,
    };
    use std::sync::{Arc, Mutex};
    use tokio::net::{TcpListener, UnixListener};
    use tokio::sync::broadcast;
    use tokio_util::codec::Framed;

    async fn spawn_mock_changes_daemon(
        boot_id: &'static str,
        initial_events: Vec<SequencedDaemonEvent>,
        live_tx: broadcast::Sender<DaemonEvent>,
        force_reset_for: Option<&'static str>,
    ) -> (
        tempfile::TempDir,
        PathBuf,
        Arc<Mutex<Vec<SequencedDaemonEvent>>>,
        Arc<Mutex<Vec<Option<String>>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let socket_path = dir.path().join("daemon.sock");
        let listener = UnixListener::bind(&socket_path).unwrap();
        let events = Arc::new(Mutex::new(initial_events));
        let events_bg = events.clone();
        let seen_since = Arc::new(Mutex::new(Vec::new()));
        let seen_since_bg = seen_since.clone();

        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut framed = Framed::new(stream, IpcCodec::new());
                let mut rx = live_tx.subscribe();
                let seen_since_conn = seen_since_bg.clone();
                let events_conn = events_bg.clone();
                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            frame = framed.next() => {
                                let Some(Ok(message)) = frame else {
                                    break;
                                };
                                let IpcPayload::Request(request) = message.payload else {
                                    continue;
                                };
                                let response = match request {
                                    Request::DeclareClient { kind, protocol_version }
                                        if kind == message.source && protocol_version == IPC_PROTOCOL_VERSION =>
                                    {
                                        IpcResponse::Ok { data: ResponseData::Ack }
                                    }
                                    Request::GetStatus => IpcResponse::Ok {
                                        data: serde_json::from_value(json!({
                                            "kind": "Status",
                                            "uptime_secs": 1,
                                            "accounts": [],
                                            "total_messages": 0,
                                            "protocol_version": IPC_PROTOCOL_VERSION,
                                            "workspace_owner_supported": true,
                                            "archive_recovery_supported": true,
                                        }))
                                        .unwrap(),
                                    },
                                    Request::GetArchiveWorkspace => IpcResponse::Ok {
                                        data: ResponseData::ArchiveWorkspace {
                                            workspace: ArchiveWorkspaceData {
                                                workspace_id: "ws-sse".into(),
                                                recovery_generation: "gen-1".into(),
                                            },
                                        },
                                    },
                                    Request::GetEventChanges { since, limit } => {
                                        seen_since_conn.lock().unwrap().push(since.clone());
                                        let snapshot = events_conn.lock().unwrap().clone();
                                        let latest_seq = snapshot.last().map_or(0, |e| e.seq);
                                        let current_cursor = format!("{boot_id}:{latest_seq}");
                                        if force_reset_for.is_some_and(|target| since.as_deref() == Some(target)) {
                                            IpcResponse::Ok {
                                                data: ResponseData::EventChanges {
                                                    cursor: current_cursor,
                                                    boot_id: boot_id.into(),
                                                    events: Vec::new(),
                                                    reset_required: true,
                                                    has_more: false,
                                                },
                                            }
                                        } else if let Some(since_str) = since {
                                            let parsed = since_str.rsplit_once(':');
                                            match parsed {
                                                Some((b, s)) if b == boot_id => {
                                                    let since_seq = s.parse::<u64>().unwrap_or(u64::MAX);
                                                    let filtered: Vec<_> = snapshot
                                                        .into_iter()
                                                        .filter(|e| e.seq > since_seq)
                                                        .collect();
                                                    let cap = limit.unwrap_or(256) as usize;
                                                    let has_more = filtered.len() > cap;
                                                    let page: Vec<_> = filtered.into_iter().take(cap).collect();
                                                    let cursor = page
                                                        .last()
                                                        .map(|e| e.cursor.clone())
                                                        .unwrap_or(current_cursor);
                                                    IpcResponse::Ok {
                                                        data: ResponseData::EventChanges {
                                                            cursor,
                                                            boot_id: boot_id.into(),
                                                            events: page,
                                                            reset_required: false,
                                                            has_more,
                                                        },
                                                    }
                                                }
                                                _ => IpcResponse::Ok {
                                                    data: ResponseData::EventChanges {
                                                        cursor: current_cursor,
                                                        boot_id: boot_id.into(),
                                                        events: Vec::new(),
                                                        reset_required: true,
                                                        has_more: false,
                                                    },
                                                },
                                            }
                                        } else {
                                            IpcResponse::Ok {
                                                data: ResponseData::EventChanges {
                                                    cursor: current_cursor,
                                                    boot_id: boot_id.into(),
                                                    events: Vec::new(),
                                                    reset_required: false,
                                                    has_more: false,
                                                },
                                            }
                                        }
                                    }
                                    other => IpcResponse::error(format!("unexpected request: {other:?}")),
                                };
                                let reply = IpcMessage {
                                    expected_workspace: None,
                                    id: message.id,
                                    source: ClientKind::Daemon,
                                    payload: IpcPayload::Response(response),
                                };
                                if framed.send(reply).await.is_err() {
                                    break;
                                }
                            }
                            live = rx.recv() => {
                                let Ok(event) = live else {
                                    break;
                                };
                                let frame = IpcMessage {
                                    expected_workspace: None,
                                    id: 0,
                                    source: ClientKind::Daemon,
                                    payload: IpcPayload::Event(event),
                                };
                                if framed.send(frame).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
            }
        });
        (dir, socket_path, events, seen_since, task)
    }

    async fn serve_app(
        socket_path: PathBuf,
        token: &str,
        heartbeat: Duration,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let state = AppState::new(crate::WebServerConfig::new(socket_path, token.into()))
            .with_sse_heartbeat(heartbeat);
        let app = crate::router::app_with_state(state);
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{addr}"), task)
    }

    #[tokio::test]
    async fn changes_endpoint_enforces_auth_and_returns_cursor_page() {
        let (live_tx, _) = broadcast::channel(16);
        let acct = AccountId::new();
        let events = vec![
            SequencedDaemonEvent {
                seq: 1,
                cursor: "boot-1:1".into(),
                event: DaemonEvent::SyncCompleted {
                    account_id: acct.clone(),
                    messages_synced: 3,
                },
            },
            SequencedDaemonEvent {
                seq: 2,
                cursor: "boot-1:2".into(),
                event: DaemonEvent::ContactsRefreshed,
            },
        ];
        let (_dir, socket, _, _, daemon_task) =
            spawn_mock_changes_daemon("boot-1", events, live_tx, None).await;
        let (base, web_task) = serve_app(socket, "secret-token", Duration::from_secs(25)).await;
        let client = reqwest::Client::new();

        let unauth = client
            .get(format!("{base}/api/v1/changes"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

        let ok = client
            .get(format!("{base}/api/v1/changes?since=boot-1:0&limit=1"))
            .bearer_auth("secret-token")
            .send()
            .await
            .unwrap();
        let status = ok.status();
        let text = ok.text().await.unwrap();
        assert_eq!(status, reqwest::StatusCode::OK, "body: {text}");
        let body: ChangesResponse = serde_json::from_str(&text).unwrap();
        assert_eq!(body.boot_id, "boot-1");
        assert_eq!(body.cursor, "boot-1:1");
        assert!(!body.reset_required);
        assert!(body.has_more);
        assert_eq!(body.events.len(), 1);
        assert_eq!(body.events[0].seq, 1);

        web_task.abort();
        daemon_task.abort();
    }

    #[tokio::test]
    async fn sse_stream_replays_last_event_id_deduplicates_live_and_sends_keepalive() {
        let (live_tx, _) = broadcast::channel(16);
        let acct = AccountId::new();
        let initial = vec![
            SequencedDaemonEvent {
                seq: 1,
                cursor: "boot-sse:1".into(),
                event: DaemonEvent::SyncCompleted {
                    account_id: acct.clone(),
                    messages_synced: 1,
                },
            },
            SequencedDaemonEvent {
                seq: 2,
                cursor: "boot-sse:2".into(),
                event: DaemonEvent::ContactsRefreshed,
            },
        ];
        let (_dir, socket, log, seen_since, daemon_task) =
            spawn_mock_changes_daemon("boot-sse", initial, live_tx.clone(), None).await;
        let (base, web_task) = serve_app(socket, "secret-token", Duration::from_millis(60)).await;
        let client = reqwest::Client::new();

        let unauth = client
            .get(format!("{base}/api/v1/events/stream"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

        let mut resp = client
            .get(format!("{base}/api/v1/events/stream"))
            .bearer_auth("secret-token")
            .header("Last-Event-ID", "boot-sse:1")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_eq!(
            resp.headers().get("content-type").unwrap(),
            "text/event-stream"
        );
        assert_eq!(
            resp.headers().get("cache-control").unwrap(),
            "no-cache, no-store"
        );
        assert_eq!(resp.headers().get("x-accel-buffering").unwrap(), "no");

        let mut collected = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        let mut live_sent = false;
        while tokio::time::Instant::now() < deadline {
            if let Ok(Ok(Some(chunk))) =
                tokio::time::timeout(Duration::from_millis(200), resp.chunk()).await
            {
                collected.push_str(&String::from_utf8_lossy(&chunk));
                if !live_sent && collected.contains("id: boot-sse:2") {
                    live_sent = true;
                    let _ = live_tx.send(DaemonEvent::ContactsRefreshed);
                    let live_event = DaemonEvent::SyncCompleted {
                        account_id: acct.clone(),
                        messages_synced: 9,
                    };
                    log.lock().unwrap().push(SequencedDaemonEvent {
                        seq: 3,
                        cursor: "boot-sse:3".into(),
                        event: live_event.clone(),
                    });
                    let _ = live_tx.send(live_event);
                }
                if collected.contains("id: boot-sse:3")
                    && collected.matches(": ping\n\n").count() > 1
                {
                    break;
                }
            }
        }

        assert!(collected.contains("id: boot-sse:2\nevent: daemon\n"));
        assert_eq!(collected.matches("id: boot-sse:2").count(), 1);
        assert!(collected.contains("id: boot-sse:3\nevent: daemon\n"));
        assert!(collected.matches(": ping\n\n").count() > 1);
        assert_eq!(
            seen_since.lock().unwrap().first(),
            Some(&Some("boot-sse:1".to_owned()))
        );

        web_task.abort();
        daemon_task.abort();
    }

    #[tokio::test]
    async fn a_stream_reader_waits_past_the_first_ping() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let app = axum::Router::new().route(
                "/",
                axum::routing::get(|| async {
                    Body::from_stream(futures::stream::unfold(0, |step| async move {
                        let frame = match step {
                            0 => ": ping\n\n",
                            1 => {
                                tokio::time::sleep(Duration::from_millis(100)).await;
                                "event: reset\ndata: 1"
                            }
                            2 => {
                                tokio::time::sleep(Duration::from_millis(100)).await;
                                "2\n\n"
                            }
                            _ => return None,
                        };
                        Some((Ok::<_, Infallible>(Bytes::from(frame)), step + 1))
                    }))
                }),
            );
            axum::serve(listener, app).await.unwrap();
        });
        let mut resp = reqwest::get(url).await.unwrap();

        let text = read_stream_until(&mut resp, "event: reset\n").await;

        assert!(text.contains("data: 12\n"), "{text:?}");
        server.abort();
    }

    #[tokio::test]
    async fn sse_stream_answers_as_soon_as_it_opens() {
        let (live_tx, _) = broadcast::channel(16);
        let (_dir, socket, _, _, daemon_task) =
            spawn_mock_changes_daemon("boot-open", vec![], live_tx, None).await;
        let (base, web_task) = serve_app(socket, "secret-token", Duration::from_secs(3600)).await;
        let mut resp = reqwest::Client::new()
            .get(format!("{base}/api/v1/events/stream"))
            .bearer_auth("secret-token")
            .send()
            .await
            .unwrap();

        let first = tokio::time::timeout(Duration::from_secs(10), resp.chunk())
            .await
            .expect("a quiet stream still sends its first frame")
            .unwrap()
            .unwrap();
        assert_eq!(&first[..], b": ping\n\n");

        web_task.abort();
        daemon_task.abort();
    }

    #[tokio::test]
    async fn sse_stream_emits_reset_event_when_cursor_cannot_be_calculated() {
        let (live_tx, _) = broadcast::channel(16);
        let (_dir, socket, _, _, daemon_task) =
            spawn_mock_changes_daemon("boot-fresh", Vec::new(), live_tx, Some("boot-old:9")).await;
        let (base, web_task) = serve_app(socket, "secret-token", Duration::from_secs(25)).await;
        let client = reqwest::Client::new();

        let mut resp = client
            .get(format!("{base}/api/v1/events/stream"))
            .bearer_auth("secret-token")
            .header("Last-Event-ID", "boot-old:9")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);

        let text = read_stream_until(&mut resp, "event: reset\n").await;
        assert!(text.contains("id: boot-fresh:0\n"));
        assert!(text.contains("\"reason\":\"cannot_calculate_changes\""));
        assert!(text.contains("\"cursor\":\"boot-fresh:0\""));

        web_task.abort();
        daemon_task.abort();
    }
}

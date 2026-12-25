use mxr_sdk::types::{
    ArchiveItemStateData, ArchiveWorkspaceData, AttachmentId, DaemonEvent, MessageId,
};
use mxr_sdk::{ops, ArchiveJournal, ConnectionState, Error, Event, Mxr, SelectedDaemonTarget};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Deserialize)]
struct DriverRequest {
    op: String,
    #[serde(default)]
    use_discovery: bool,
    #[serde(default)]
    socket_path: Option<String>,
    #[serde(default)]
    workspace: Option<ArchiveWorkspaceData>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    cancel_after_ms: Option<u64>,
    #[serde(default)]
    message_id: Option<String>,
    #[serde(default)]
    attachment_id: Option<String>,
    #[serde(default)]
    until_event: Option<String>,
}

struct State {
    session: Option<Mxr>,
    active: Option<Mxr>,
    selection_changed: Arc<AtomicBool>,
}

fn classify_error(error: &Error, selection_changed: &AtomicBool) -> &'static str {
    match error {
        Error::SelectionChanged => "selection_changed",
        Error::SessionEnded if selection_changed.load(Ordering::SeqCst) => "selection_changed",
        Error::Incompatible { .. } => "protocol_mismatch",
        Error::Timeout { .. } => "timeout",
        Error::Disconnected { .. } | Error::Unavailable { .. } => "network_error",
        Error::Daemon { code, .. } if code == "workspace_conflict" => "workspace_conflict",
        Error::Daemon { code, .. } if code == "unauthorized" => "unauthorized",
        Error::Daemon { .. } => "daemon_error",
        Error::NoWorkspace { .. } => "workspace_conflict",
        Error::Local { .. } | Error::UnexpectedReply { .. } | Error::SessionEnded => "unknown",
        _ => "unknown",
    }
}

fn daemon_event_name(event: &DaemonEvent) -> &'static str {
    match event {
        DaemonEvent::ServerStopping { .. } => "ServerStopping",
        DaemonEvent::SyncCompleted { .. } => "SyncCompleted",
        DaemonEvent::SyncError { .. } => "SyncError",
        DaemonEvent::NewMessages { .. } => "NewMessages",
        DaemonEvent::PeopleAndTodosArrived { .. } => "PeopleAndTodosArrived",
        DaemonEvent::MessageUnsnoozed { .. } => "MessageUnsnoozed",
        DaemonEvent::ReminderTriggered { .. } => "ReminderTriggered",
        DaemonEvent::LabelCountsUpdated { .. } => "LabelCountsUpdated",
        DaemonEvent::DraftSyncUpdated { .. } => "DraftSyncUpdated",
        DaemonEvent::OperationStarted { .. } => "OperationStarted",
        DaemonEvent::OperationProgress { .. } => "OperationProgress",
        DaemonEvent::OperationCompleted { .. } => "OperationCompleted",
        DaemonEvent::OperationFailed { .. } => "OperationFailed",
        DaemonEvent::OperationCancelled { .. } => "OperationCancelled",
        DaemonEvent::MutationReconciliationFailed { .. } => "MutationReconciliationFailed",
        DaemonEvent::EventsLagged { .. } => "EventsLagged",
        DaemonEvent::ThreadGistReady { .. } => "ThreadGistReady",
        DaemonEvent::ReplyLaterReturned { .. } => "ReplyLaterReturned",
        DaemonEvent::AssistantUpdated { .. } => "AssistantUpdated",
        DaemonEvent::ModesChanged { .. } => "ModesChanged",
        DaemonEvent::ImportantBreakthrough { .. } => "ImportantBreakthrough",
        DaemonEvent::AccountAddressesChanged { .. } => "AccountAddressesChanged",
        DaemonEvent::ContactsRefreshed => "ContactsRefreshed",
        DaemonEvent::MailChanged { .. } => "MailChanged",
        DaemonEvent::Unknown => "Unknown",
    }
}

fn require_client(state: &State) -> Result<&Mxr, (&'static str, String)> {
    state
        .active
        .as_ref()
        .ok_or(("not_connected", "driver is not connected".to_string()))
}

async fn handle(state: &mut State, req: DriverRequest) -> Result<Value, (&'static str, String)> {
    match req.op.as_str() {
        "capabilities" => Ok(json!({
            "name": "mxr-sdk-rust-ipc",
            "version": env!("CARGO_PKG_VERSION"),
            "language": "rust",
            "transports": ["ipc"],
            "features": {
                "selection_discovery": true,
                "own_host_selection": true,
                "token_refresh": false,
                "cancellation": true,
                "live_events": true,
                "archive_workflow": true,
                "attachments": true
            }
        })),

        "connect" => {
            state.session = None;
            state.active = None;
            let selection_changed = Arc::new(AtomicBool::new(false));
            state.selection_changed = selection_changed.clone();
            let flag = selection_changed.clone();
            let mut builder = Mxr::builder().on_event(move |event| {
                if matches!(event, Event::Connection(ConnectionState::SelectionChanged)) {
                    flag.store(true, Ordering::SeqCst);
                }
            });
            if let Some(ms) = req.timeout_ms {
                builder = builder.timeout(Some(Duration::from_millis(ms)));
            }
            if !req.use_discovery {
                if let Some(sock) = req.socket_path {
                    builder = builder.daemon(SelectedDaemonTarget::from(PathBuf::from(sock)));
                }
            }
            let session = builder
                .connect()
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let own_host = session.is_remote() && session.remote_capabilities().is_none();
            let kind = if session.is_remote() && session.remote_capabilities().is_some() {
                "remote"
            } else {
                "local"
            };
            let workspace = session.workspace();
            let active = match req.workspace {
                Some(ws) => session.for_workspace(ws),
                None => session.clone(),
            };
            state.session = Some(session);
            state.active = Some(active);
            Ok(json!({
                "connected": true,
                "kind": kind,
                "own_host": own_host,
                "workspace": workspace,
                "protocol_version": null
            }))
        }

        "pin_workspace" => {
            let base = state
                .session
                .as_ref()
                .ok_or(("not_connected", "driver is not connected".to_string()))?;
            let ws = req
                .workspace
                .ok_or(("invalid_request", "missing workspace".to_string()))?;
            state.active = Some(base.for_workspace(ws));
            Ok(json!({ "pinned": true }))
        }

        "status" => {
            let client = require_client(state)?;
            let status = client
                .call(ops::GetStatus)
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            Ok(json!({
                "ok": true,
                "protocol_version": status.protocol_version
            }))
        }

        "safe_read" => {
            let client = require_client(state)?;
            let count = client
                .call(ops::Count::new("is:inbox"))
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            Ok(json!({ "count": count }))
        }

        "mutation" => {
            let client = require_client(state)?;
            let name = req
                .name
                .ok_or(("invalid_request", "missing label name".to_string()))?;
            let _ = client
                .call(ops::CreateLabel::new(name))
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            Ok(json!({ "created": true }))
        }

        "cancel_read" => {
            let client = require_client(state)?;
            let after = Duration::from_millis(req.cancel_after_ms.unwrap_or(80));
            let call = client.call(ops::Count::new("is:inbox"));
            match tokio::time::timeout(after, call).await {
                Ok(Ok(_)) => Ok(json!({ "completed": true })),
                Ok(Err(e)) => Err((classify_error(&e, &state.selection_changed), e.to_string())),
                Err(_) => Err(("cancelled", "caller cancelled in-flight future".to_string())),
            }
        }

        "read_mail_roundtrip" => {
            let client = require_client(state)?;
            let accounts = client
                .call(ops::ListAccounts)
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let threads = client
                .call(ops::ListThreads::new().limit(20))
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let first = threads
                .first()
                .ok_or(("daemon_error", "no threads returned".to_string()))?;
            let thread = client
                .call(ops::GetThread::new(first.id.clone()))
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let sample_message = thread
                .messages
                .first()
                .ok_or(("daemon_error", "thread had no messages".to_string()))?;
            let body = client
                .call(ops::GetBody::new(sample_message.id.clone()))
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let body_len = body
                .text_plain
                .as_deref()
                .or(body.text_html.as_deref())
                .map_or(0, str::len);
            let search = client
                .call(ops::Search::new("is:inbox").limit(10))
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;

            let mut attachment_message_id: Option<String> = None;
            let mut attachment_id: Option<String> = None;
            let att_search = client
                .call(ops::Search::new("has:attachment").limit(10))
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            for hit in &att_search.results {
                let candidate_body = client
                    .call(ops::GetBody::new(hit.message_id.clone()))
                    .await
                    .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
                if let Some(att) = candidate_body.attachments.first() {
                    attachment_message_id = Some(hit.message_id.to_string());
                    attachment_id = Some(att.id.to_string());
                    break;
                }
            }

            Ok(json!({
                "accounts": accounts.len(),
                "threads": threads.len(),
                "body_len": body_len,
                "search_hits": search.results.len(),
                "sample_message_id": sample_message.id.to_string(),
                "attachment_message_id": attachment_message_id,
                "attachment_id": attachment_id
            }))
        }

        "archive_workflow" => {
            let client = require_client(state)?;
            let raw_id = req
                .message_id
                .ok_or(("invalid_request", "missing message_id".to_string()))?;
            let message_id: MessageId = raw_id
                .parse()
                .map_err(|_| ("invalid_request", format!("invalid message_id {raw_id}")))?;
            let dir = tempfile::tempdir().map_err(|e| ("unknown", e.to_string()))?;
            let journal =
                ArchiveJournal::new(dir.path()).map_err(|e| ("unknown", e.to_string()))?;
            let reviewed = client
                .preview_archive(&journal, vec![message_id])
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let submitted = client
                .submit_archive(&journal, &reviewed.identity.operation_id)
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let settled = client
                .wait_for_archive(submitted.identity)
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            let completed = settled
                .items
                .iter()
                .all(|item| item.state == ArchiveItemStateData::Completed);
            Ok(json!({
                "accepted": settled.accepted,
                "running": settled.running,
                "completed": completed,
                "operation_id": settled.identity.operation_id
            }))
        }

        "download_attachment" => {
            let client = require_client(state)?;
            let raw_msg = req
                .message_id
                .ok_or(("invalid_request", "missing message_id".to_string()))?;
            let raw_att = req
                .attachment_id
                .ok_or(("invalid_request", "missing attachment_id".to_string()))?;
            let message_id: MessageId = raw_msg
                .parse()
                .map_err(|_| ("invalid_request", format!("invalid message_id {raw_msg}")))?;
            let attachment_id: AttachmentId = raw_att.parse().map_err(|_| {
                (
                    "invalid_request",
                    format!("invalid attachment_id {raw_att}"),
                )
            })?;
            let dir = tempfile::tempdir().map_err(|e| ("unknown", e.to_string()))?;
            let dest = dir.path().join("downloaded.bin");
            let file = client
                .download_attachment(message_id, attachment_id, dest, true)
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;
            Ok(json!({
                "filename": file.filename,
                "length_bytes": file.length_bytes,
                "sha256": file.sha256
            }))
        }

        "collect_events" => {
            let client = require_client(state)?;
            let until_event = req.until_event.unwrap_or_default();
            let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(8_000));
            let mut stream = client.events();
            let _ = client
                .call(ops::Ping)
                .await
                .map_err(|e| (classify_error(&e, &state.selection_changed), e.to_string()))?;

            let mut events = Vec::new();
            let mut saw_reconnect = false;
            let mut saw_lag_or_reset = false;
            let mut saw_unknown = false;

            let collect = async {
                while let Some(ev) = stream.next().await {
                    match ev {
                        Event::Connection(ConnectionState::Connected) => {
                            saw_reconnect = true;
                        }
                        Event::Lagged(_) => {
                            saw_lag_or_reset = true;
                        }
                        Event::Daemon(daemon_event) => {
                            let name = daemon_event_name(&daemon_event);
                            if name == "EventsLagged" {
                                saw_lag_or_reset = true;
                            }
                            if name == "Unknown" {
                                saw_unknown = true;
                            }
                            events.push(json!({ "type": name }));
                            if name == until_event {
                                break;
                            }
                        }
                        Event::Connection(_) | Event::Workspace(_) => {}
                    }
                }
            };
            let _ = tokio::time::timeout(timeout, collect).await;
            Ok(json!({
                "events": events,
                "saw_reconnect": saw_reconnect,
                "saw_lag_or_reset": saw_lag_or_reset,
                "saw_unknown": saw_unknown
            }))
        }

        "disconnect" | "teardown" => {
            state.session = None;
            state.active = None;
            Ok(json!({ "ok": true }))
        }

        other => Err(("unknown", format!("unsupported op: {other}"))),
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let mut state = State {
        session: None,
        active: None,
        selection_changed: Arc::new(AtomicBool::new(false)),
    };
    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<DriverRequest>(trimmed) {
            Ok(req) => {
                let is_teardown = req.op == "teardown";
                let payload = match handle(&mut state, req).await {
                    Ok(result) => json!({ "ok": true, "result": result }),
                    Err((code, message)) => {
                        json!({ "ok": false, "error": message, "error_code": code })
                    }
                };
                if write_line(&mut stdout, &payload).await.is_err() || is_teardown {
                    break;
                }
                continue;
            }
            Err(err) => json!({
                "ok": false,
                "error": err.to_string(),
                "error_code": "invalid_json"
            }),
        };
        if write_line(&mut stdout, &response).await.is_err() {
            break;
        }
    }
}

async fn write_line(stdout: &mut tokio::io::Stdout, value: &Value) -> std::io::Result<()> {
    let mut line = serde_json::to_string(value).unwrap_or_else(|_| {
        "{\"ok\":false,\"error\":\"serialization failed\",\"error_code\":\"unknown\"}".to_string()
    });
    line.push('\n');
    stdout.write_all(line.as_bytes()).await?;
    stdout.flush().await
}

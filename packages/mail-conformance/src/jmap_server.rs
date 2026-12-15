//! Loopback RFC 8620 / RFC 8621 JMAP server backed by `ShadowMailboxStore`.

use crate::mailbox::{extract_header, normalize_message_id, FlagUpdateMode, ShadowMailboxStore};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// One JMAP `EmailSubmission/set` record captured by the loopback server.
#[derive(Debug, Clone)]
pub struct CapturedJmapSubmission {
    pub email_id: String,
    pub mail_from: String,
    pub rcpt_to: Vec<String>,
}

/// Protocol counters tracked by the loopback JMAP server.
#[derive(Debug, Default)]
pub struct JmapCounters {
    pub session_fetches: AtomicUsize,
    pub api_calls: AtomicUsize,
    pub cannot_calc_returned: AtomicUsize,
}

/// Handle to a running loopback JMAP server.
pub struct JmapServerHandle {
    pub port: u16,
    pub store: ShadowMailboxStore,
    submissions: Arc<Mutex<Vec<CapturedJmapSubmission>>>,
    counters: Arc<JmapCounters>,
    task: JoinHandle<()>,
}

impl JmapServerHandle {
    pub async fn start(store: ShadowMailboxStore) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let shared = store.clone();
        let submissions = Arc::new(Mutex::new(Vec::new()));
        let sub_shared = Arc::clone(&submissions);
        let counters = Arc::new(JmapCounters::default());
        let counters_shared = Arc::clone(&counters);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_store = shared.clone();
                let conn_subs = Arc::clone(&sub_shared);
                let conn_counters = Arc::clone(&counters_shared);
                tokio::spawn(async move {
                    let _ =
                        handle_jmap_conn(stream, port, conn_store, conn_subs, conn_counters).await;
                });
            }
        });
        Ok(Self {
            port,
            store,
            submissions,
            counters,
            task,
        })
    }

    pub fn session_url(&self) -> String {
        format!("http://127.0.0.1:{}/.well-known/jmap", self.port)
    }

    pub fn submissions(&self) -> Vec<CapturedJmapSubmission> {
        self.submissions
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn session_fetches(&self) -> usize {
        self.counters.session_fetches.load(Ordering::SeqCst)
    }

    pub fn api_calls(&self) -> usize {
        self.counters.api_calls.load(Ordering::SeqCst)
    }

    pub fn cannot_calc_returned(&self) -> usize {
        self.counters.cannot_calc_returned.load(Ordering::SeqCst)
    }
}

impl Drop for JmapServerHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn handle_jmap_conn(
    stream: TcpStream,
    port: u16,
    store: ShadowMailboxStore,
    submissions: Arc<Mutex<Vec<CapturedJmapSubmission>>>,
    counters: Arc<JmapCounters>,
) -> std::io::Result<()> {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let mut req_line = String::new();
    let n = reader.read_line(&mut req_line).await?;
    if n == 0 {
        return Ok(());
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    let mut content_length = 0usize;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).await?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse::<usize>().unwrap_or(0).min(2 * 1024 * 1024);
            }
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        let _ = reader.read_exact(&mut body).await;
    }

    let (status, json_body) = if method == "GET" && path == "/.well-known/jmap" {
        counters.session_fetches.fetch_add(1, Ordering::SeqCst);
        let session = json!({
            "capabilities": {
                "urn:ietf:params:jmap:core": {
                    "maxSizeUpload": 50000000,
                    "maxConcurrentUpload": 4,
                    "maxSizeRequest": 10000000,
                    "maxConcurrentRequests": 4,
                    "maxCallsInRequest": 32,
                    "maxObjectsInGet": 500,
                    "maxObjectsInSet": 500,
                    "collationAlgorithms": ["i;ascii-casemap"]
                },
                "urn:ietf:params:jmap:mail": {},
                "urn:ietf:params:jmap:submission": {}
            },
            "accounts": {
                "acc-1": {
                    "name": "user@conformance.test",
                    "isPersonal": true,
                    "isReadOnly": false,
                    "accountCapabilities": {
                        "urn:ietf:params:jmap:mail": {},
                        "urn:ietf:params:jmap:submission": {}
                    }
                }
            },
            "primaryAccounts": {
                "urn:ietf:params:jmap:mail": "acc-1",
                "urn:ietf:params:jmap:submission": "acc-1"
            },
            "username": "user@conformance.test",
            "apiUrl": format!("http://127.0.0.1:{port}/jmap/api"),
            "downloadUrl": format!("http://127.0.0.1:{port}/jmap/download/{{accountId}}/{{blobId}}/{{name}}"),
            "uploadUrl": format!("http://127.0.0.1:{port}/jmap/upload/{{accountId}}/"),
            "eventSourceUrl": format!("http://127.0.0.1:{port}/jmap/events"),
            "state": format!("s{}", store.jmap_state())
        });
        ("200 OK", session.to_string())
    } else if method == "POST" && path == "/jmap/api" {
        counters.api_calls.fetch_add(1, Ordering::SeqCst);
        let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let resp = dispatch_jmap_request(&parsed, &store, &submissions, &counters);
        ("200 OK", resp.to_string())
    } else {
        ("404 Not Found", json!({"error": "not found"}).to_string())
    };

    let http = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len()
    );
    writer.write_all(http.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

fn dispatch_jmap_request(
    req: &Value,
    store: &ShadowMailboxStore,
    submissions: &Arc<Mutex<Vec<CapturedJmapSubmission>>>,
    counters: &JmapCounters,
) -> Value {
    let calls = req
        .get("methodCalls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut responses: Vec<Value> = Vec::new();
    let mut prior_results: BTreeMap<String, Value> = BTreeMap::new();

    for call in calls {
        let Some(arr) = call.as_array() else {
            continue;
        };
        if arr.len() < 3 {
            continue;
        }
        let method = arr[0].as_str().unwrap_or("");
        let mut args = arr[1].clone();
        let call_id = arr[2].as_str().unwrap_or("c0").to_string();
        resolve_backrefs(&mut args, &prior_results);

        let account_id = args.get("accountId").and_then(Value::as_str);
        if account_id.is_none() {
            responses.push(json!(["error", {"type": "invalidArguments", "description": "accountId required"}, call_id]));
            continue;
        }
        if account_id != Some("acc-1") {
            responses.push(json!(["error", {"type": "accountNotFound"}, call_id]));
            continue;
        }

        let state = format!("s{}", store.jmap_state());
        let (resp_name, resp_val) = match method {
            "Mailbox/get" => {
                let list: Vec<Value> = store
                    .list_folders()
                    .into_iter()
                    .map(|f| {
                        json!({
                            "id": f.name,
                            "name": f.name,
                            "role": f.special_use.map(|s| s.jmap_role()),
                            "totalEmails": f.messages.len(),
                        })
                    })
                    .collect();
                (
                    "Mailbox/get",
                    json!({ "accountId": "acc-1", "state": state, "list": list, "notFound": [] }),
                )
            }
            "Email/query" => {
                let filter_mb = args
                    .get("filter")
                    .and_then(|f| f.get("inMailbox"))
                    .and_then(Value::as_str);
                let mut ids = Vec::new();
                for f in store.list_folders() {
                    if let Some(mb) = filter_mb {
                        if !f.name.eq_ignore_ascii_case(mb) {
                            continue;
                        }
                    }
                    for m in f.messages {
                        ids.push(format!("{}:{}", f.name, m.uid));
                    }
                }
                (
                    "Email/query",
                    json!({
                        "accountId": "acc-1",
                        "queryState": state,
                        "canCalculateChanges": true,
                        "position": 0,
                        "ids": ids
                    }),
                )
            }
            "Email/get" => {
                let req_ids: Option<Vec<String>> =
                    args.get("ids").and_then(Value::as_array).map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(ToString::to_string))
                            .collect()
                    });
                let mut list = Vec::new();
                let mut found = Vec::new();
                for f in store.list_folders() {
                    for m in f.messages {
                        let eid = format!("{}:{}", f.name, m.uid);
                        if let Some(ref want) = req_ids {
                            if !want.contains(&eid) {
                                continue;
                            }
                        }
                        found.push(eid.clone());
                        let mut keywords = serde_json::Map::new();
                        for fl in &m.flags {
                            if fl.eq_ignore_ascii_case("\\Seen") {
                                keywords.insert("$seen".to_string(), Value::Bool(true));
                            } else if fl.eq_ignore_ascii_case("\\Flagged") {
                                keywords.insert("$flagged".to_string(), Value::Bool(true));
                            }
                        }
                        let mut mboxes = serde_json::Map::new();
                        mboxes.insert(f.name.clone(), Value::Bool(true));
                        let subject = extract_header(&m.raw, "subject").unwrap_or_default();
                        let from = extract_header(&m.raw, "from").unwrap_or_default();
                        let mid = m.message_id.as_deref().map(normalize_message_id);
                        let text = String::from_utf8_lossy(&m.raw);
                        let body = text
                            .split_once("\r\n\r\n")
                            .or_else(|| text.split_once("\n\n"))
                            .map(|(_, b)| b.to_string())
                            .unwrap_or_default();
                        list.push(json!({
                            "id": eid,
                            "threadId": mid.clone().unwrap_or_else(|| eid.clone()),
                            "mailboxIds": mboxes,
                            "keywords": keywords,
                            "messageId": mid.map(|x| vec![x]).unwrap_or_default(),
                            "subject": subject,
                            "from": [{ "email": from }],
                            "bodyValues": { "1": { "value": body } }
                        }));
                    }
                }
                let not_found: Vec<String> = req_ids
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|id| !found.contains(id))
                    .collect();
                (
                    "Email/get",
                    json!({ "accountId": "acc-1", "state": state, "list": list, "notFound": not_found }),
                )
            }
            "Email/changes" => {
                if store.take_jmap_cannot_calculate_changes() {
                    counters.cannot_calc_returned.fetch_add(1, Ordering::SeqCst);
                    (
                        "error",
                        json!({ "type": "cannotCalculateChanges", "description": "state expired" }),
                    )
                } else {
                    let mut created = Vec::new();
                    for f in store.list_folders() {
                        for m in f.messages {
                            created.push(format!("{}:{}", f.name, m.uid));
                        }
                    }
                    (
                        "Email/changes",
                        json!({
                            "accountId": "acc-1",
                            "oldState": args.get("sinceState").and_then(Value::as_str).unwrap_or("s0"),
                            "newState": state,
                            "hasMoreChanges": false,
                            "created": created,
                            "updated": [],
                            "destroyed": []
                        }),
                    )
                }
            }
            "Email/set" => {
                let mut updated = serde_json::Map::new();
                if let Some(upd) = args.get("update").and_then(Value::as_object) {
                    for (eid, patch) in upd {
                        if let Some((folder, uid_s)) = eid.split_once(':') {
                            if let Ok(uid) = uid_s.parse::<u32>() {
                                if let Some(kws) = patch.get("keywords").and_then(Value::as_object)
                                {
                                    let mut flags = Vec::new();
                                    if kws.get("$seen").and_then(Value::as_bool) == Some(true) {
                                        flags.push("\\Seen".to_string());
                                    }
                                    if kws.get("$flagged").and_then(Value::as_bool) == Some(true) {
                                        flags.push("\\Flagged".to_string());
                                    }
                                    let _ = store.update_flags(
                                        folder,
                                        &[uid],
                                        FlagUpdateMode::Replace,
                                        &flags,
                                    );
                                }
                                updated.insert(eid.clone(), Value::Null);
                            }
                        }
                    }
                }
                (
                    "Email/set",
                    json!({
                        "accountId": "acc-1",
                        "oldState": state,
                        "newState": format!("s{}", store.jmap_state()),
                        "created": {},
                        "updated": updated,
                        "destroyed": []
                    }),
                )
            }
            "EmailSubmission/set" => {
                let mut created = serde_json::Map::new();
                if let Some(cr) = args.get("create").and_then(Value::as_object) {
                    for (cid, obj) in cr {
                        let email_id = obj
                            .get("emailId")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let mail_from = obj
                            .get("envelope")
                            .and_then(|e| e.get("mailFrom"))
                            .and_then(|m| m.get("email"))
                            .and_then(Value::as_str)
                            .unwrap_or("user@conformance.test")
                            .to_string();
                        let rcpt_to = obj
                            .get("envelope")
                            .and_then(|e| e.get("rcptTo"))
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|v| {
                                        v.get("email")
                                            .and_then(Value::as_str)
                                            .map(ToString::to_string)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        if let Ok(mut guard) = submissions.lock() {
                            guard.push(CapturedJmapSubmission {
                                email_id,
                                mail_from,
                                rcpt_to,
                            });
                        }
                        created.insert(cid.clone(), json!({ "id": format!("sub-{cid}") }));
                    }
                }
                (
                    "EmailSubmission/set",
                    json!({
                        "accountId": "acc-1",
                        "oldState": state,
                        "newState": format!("s{}", store.jmap_state()),
                        "created": created
                    }),
                )
            }
            _ => ("error", json!({ "type": "unknownMethod" })),
        };
        prior_results.insert(call_id.clone(), resp_val.clone());
        responses.push(json!([resp_name, resp_val, call_id]));
    }

    json!({
        "methodResponses": responses,
        "sessionState": format!("s{}", store.jmap_state())
    })
}

fn resolve_backrefs(args: &mut Value, prior: &BTreeMap<String, Value>) {
    let Some(obj) = args.as_object_mut() else {
        return;
    };
    let mut replacements = Vec::new();
    for (k, v) in obj.iter() {
        if let Some(target_key) = k.strip_prefix('#') {
            if let (Some(ref_of), Some(path)) = (
                v.get("resultOf").and_then(Value::as_str),
                v.get("path").and_then(Value::as_str),
            ) {
                if let Some(src) = prior.get(ref_of) {
                    if let Some(resolved) = src.pointer(path) {
                        replacements.push((k.clone(), target_key.to_string(), resolved.clone()));
                    }
                }
            }
        }
    }
    for (old_k, new_k, val) in replacements {
        obj.remove(&old_k);
        obj.insert(new_k, val);
    }
}

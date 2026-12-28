//! "All accounts" with a Gmail-shaped default account and an IMAP-shaped
//! second account: every row is judged by its own account's labels, the
//! sidebar is built from mailbox roles, and counts come from the daemon.

use super::*;
use mxr_core::{LabelId, LabelKind};
use std::sync::{Arc, Mutex};

struct World {
    gmail: AccountId,
    imap: AccountId,
    gmail_labels: Vec<Label>,
    imap_labels: Vec<Label>,
}

fn system_label(account: &AccountId, name: &str, provider_id: &str) -> Label {
    Label {
        id: LabelId::from_scoped_provider_id(account, "test", provider_id),
        account_id: account.clone(),
        name: name.into(),
        kind: LabelKind::System,
        color: None,
        provider_id: provider_id.into(),
        unread_count: 1,
        total_count: 10,
        role: None,
    }
}

impl World {
    /// Gmail names its system labels `INBOX`/`SENT`/`DRAFT`/`STARRED`; the
    /// IMAP adapter maps special-use folders to `INBOX`/`SENT`/`SPAM` names
    /// with the folder's own name as provider id, and has no STARRED label.
    fn new() -> Self {
        let gmail = AccountId::new();
        let imap = AccountId::new();
        let gmail_labels = vec![
            system_label(&gmail, "INBOX", "INBOX"),
            system_label(&gmail, "SENT", "SENT"),
            system_label(&gmail, "DRAFT", "DRAFT"),
            system_label(&gmail, "STARRED", "STARRED"),
        ];
        let imap_labels = vec![
            system_label(&imap, "INBOX", "INBOX"),
            system_label(&imap, "SENT", "Sent Items"),
            system_label(&imap, "SPAM", "Junk"),
        ];
        Self {
            gmail,
            imap,
            gmail_labels,
            imap_labels,
        }
    }

    fn gmail_label(&self, name: &str) -> &Label {
        self.gmail_labels.iter().find(|l| l.name == name).unwrap()
    }
}

fn envelope(account: &AccountId, thread: &ThreadId, subject: &str, minutes_ago: i64) -> Envelope {
    let mut envelope = sample_envelope();
    envelope.account_id = account.clone();
    envelope.thread_id = thread.clone();
    envelope.subject = subject.into();
    envelope.date = Utc::now() - chrono::Duration::minutes(minutes_ago);
    envelope
}

fn thread_of(account: &AccountId, envelopes: &[&Envelope]) -> Thread {
    let mut thread = sample_thread(envelopes[0]);
    thread.account_id = account.clone();
    thread.message_count = envelopes.len() as u32;
    thread.message_ids = envelopes.iter().map(|e| e.id.clone()).collect();
    thread
}

async fn serve_world(
    socket_path: PathBuf,
    world: &World,
    envelopes: Vec<Envelope>,
    threads: Vec<Thread>,
    counts: Vec<mxr_protocol::SystemMailboxCount>,
) -> (tokio::task::JoinHandle<()>, std::net::SocketAddr) {
    serve_world_recording(socket_path, world, envelopes, threads, counts, None).await
}

/// Every request the bridge sent the fake daemon, when a recorder is given.
type Seen = Arc<Mutex<Vec<Request>>>;

async fn serve_world_recording(
    socket_path: PathBuf,
    world: &World,
    envelopes: Vec<Envelope>,
    threads: Vec<Thread>,
    counts: Vec<mxr_protocol::SystemMailboxCount>,
    seen: Option<Seen>,
) -> (tokio::task::JoinHandle<()>, std::net::SocketAddr) {
    let default_labels = world.gmail_labels.clone();
    let all_labels = world
        .gmail_labels
        .iter()
        .chain(world.imap_labels.iter())
        .cloned()
        .collect::<Vec<_>>();
    let ipc = spawn_fake_ipc_server(
        &socket_path,
        move |request| {
            if let Some(seen) = &seen {
                seen.lock().unwrap().push(request.clone());
            }
            let data = match request {
                Request::GetStatus => sample_status(),
                Request::ListLabels { account_id, .. }
                    if account_id.as_ref().is_some_and(|account_id| {
                        all_labels
                            .iter()
                            .all(|label| label.account_id != *account_id)
                    }) =>
                {
                    ResponseData::Ack
                }
                Request::ListLabels {
                    all_accounts,
                    account_id,
                } => ResponseData::Labels {
                    labels: match account_id {
                        Some(account_id) => all_labels
                            .iter()
                            .filter(|label| label.account_id == account_id)
                            .cloned()
                            .collect(),
                        None if all_accounts => all_labels.clone(),
                        None => default_labels.clone(),
                    },
                },
                Request::SystemMailboxCounts { .. } => ResponseData::SystemMailboxCounts {
                    mailboxes: counts.clone(),
                },
                Request::ListCategories { .. } => ResponseData::Categories {
                    categories: Vec::new(),
                },
                Request::Search { .. } => ResponseData::SearchResults {
                    limit: None,
                    results: envelopes
                        .iter()
                        .filter(|e| e.subject.contains("match"))
                        .map(|e| SearchResultItem {
                            message_id: e.id.clone(),
                            account_id: e.account_id.clone(),
                            thread_id: e.thread_id.clone(),
                            score: 1.0,
                            mode: mxr_core::types::SearchMode::Lexical,
                        })
                        .collect(),
                    total: 1,
                    has_more: false,
                    next_offset: None,
                    explain: None,
                    degraded: None,
                },
                Request::RunSavedSearch { offset, .. } => ResponseData::SearchResults {
                    limit: None,
                    results: envelopes
                        .iter()
                        .filter(|e| e.subject.contains("match"))
                        .map(|e| SearchResultItem {
                            message_id: e.id.clone(),
                            account_id: e.account_id.clone(),
                            thread_id: e.thread_id.clone(),
                            score: 1.0,
                            mode: mxr_core::types::SearchMode::Lexical,
                        })
                        .collect(),
                    total: 1,
                    has_more: offset == 0,
                    next_offset: None,
                    explain: None,
                    degraded: None,
                },
                Request::ListSavedSearches => ResponseData::SavedSearches {
                    searches: Vec::new(),
                },
                Request::ListSubscriptions { .. } => ResponseData::Subscriptions {
                    subscriptions: Vec::new(),
                },
                Request::ListThreads {
                    thread_ids,
                    saved_search,
                    offset,
                    ..
                } => ResponseData::Threads {
                    threads: threads
                        .iter()
                        .filter(|t| thread_ids.is_empty() || thread_ids.contains(&t.id))
                        .cloned()
                        .collect(),
                    scope_message_ids: saved_search.as_ref().map(|_| {
                        envelopes
                            .iter()
                            .filter(|e| e.subject.contains("match"))
                            .map(|e| e.id.clone())
                            .collect()
                    }),
                    has_more: saved_search.as_ref().map(|_| offset == 0),
                    degraded: None,
                },
                Request::ListEnvelopes { .. } => ResponseData::Envelopes {
                    envelopes: envelopes.clone(),
                },
                Request::ListEnvelopesByIds { message_ids } => ResponseData::Envelopes {
                    envelopes: envelopes
                        .iter()
                        .filter(|e| message_ids.contains(&e.id))
                        .cloned()
                        .collect(),
                },
                Request::ListCommitments { .. } => ResponseData::CommitmentList {
                    commitments: Vec::new(),
                },
                other => return Some(Response::error(format!("unexpected: {other:?}"))),
            };
            Some(Response::Ok { data })
        },
        None,
    )
    .await;
    let addr = bind_and_serve(
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        0,
        WebServerConfig::new(socket_path, TEST_AUTH_TOKEN.into()),
    )
    .await
    .unwrap();
    (ipc, addr)
}

async fn get_json(addr: std::net::SocketAddr, query: &str) -> serde_json::Value {
    get_path(addr, &format!("mailbox?{query}")).await
}

async fn get_path(addr: std::net::SocketAddr, query: &str) -> serde_json::Value {
    let response = test_http_client()
        .get(format!("http://{addr}/{query}"))
        .header("x-mxr-bridge-token", TEST_AUTH_TOKEN)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let body = response.text().await.unwrap();
    assert_eq!(status, reqwest::StatusCode::OK, "{query}: {body}");
    serde_json::from_str(&body).unwrap()
}

fn rows(json: &serde_json::Value) -> Vec<serde_json::Value> {
    json["mailbox"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["rows"].as_array().unwrap().iter().cloned())
        .collect()
}

#[tokio::test]
async fn all_mail_never_covers_a_message_in_spam_or_trash() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let thread = ThreadId::new();
    let mut kept = envelope(&world.imap, &thread, "Lease renewal", 30);
    kept.label_provider_ids = vec!["INBOX".into()];
    let mut junk = envelope(&world.imap, &thread, "Re: Lease renewal", 5);
    junk.label_provider_ids = vec!["Junk".into()];
    let gone_thread = ThreadId::new();
    let mut gone = envelope(&world.gmail, &gone_thread, "Old offer", 10);
    gone.label_provider_ids = vec!["TRASH".into()];
    let threads = vec![
        thread_of(&world.gmail, &[&gone]),
        thread_of(&world.imap, &[&kept, &junk]),
    ];
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![kept.clone(), junk, gone],
        threads,
        Vec::new(),
    )
    .await;

    let rows = rows(&get_json(addr, "lens_kind=all_mail&view=threads").await);
    let covered: Vec<&serde_json::Value> = rows.iter().map(|row| &row["message_ids"]).collect();
    assert_eq!(covered, [&json!([kept.id.to_string()])]);
}

#[tokio::test]
async fn trashing_a_sent_row_targets_only_the_sent_message_on_another_provider() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let thread = ThreadId::new();
    let mut sent = envelope(&world.imap, &thread, "Sent note", 30);
    sent.label_provider_ids = vec!["Sent Items".into()];
    let mut reply = envelope(&world.imap, &thread, "Re: Sent note", 5);
    reply.label_provider_ids = vec!["INBOX".into()];
    let gmail_thread = ThreadId::new();
    let mut gmail_sent = envelope(&world.gmail, &gmail_thread, "Gmail sent", 10);
    gmail_sent.label_provider_ids = vec!["SENT".into()];
    let threads = vec![
        thread_of(&world.gmail, &[&gmail_sent]),
        thread_of(&world.imap, &[&sent, &reply]),
    ];
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![sent.clone(), reply.clone(), gmail_sent.clone()],
        threads,
        Vec::new(),
    )
    .await;

    let sent_label = world.gmail_label("SENT").id.clone();
    let json = get_json(
        addr,
        &format!("lens_kind=label&label_id={sent_label}&view=threads"),
    )
    .await;
    let rows = rows(&json);
    assert_eq!(rows.len(), 2);
    let ids = |row: &serde_json::Value| -> Vec<String> {
        row["message_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap().to_string())
            .collect()
    };
    let imap_row = rows
        .iter()
        .find(|row| row["account_id"] == world.imap.to_string())
        .unwrap();
    assert_eq!(
        ids(imap_row),
        vec![sent.id.to_string()],
        "a row action must not reach the inbox reply"
    );
    let gmail_row = rows
        .iter()
        .find(|row| row["account_id"] == world.gmail.to_string())
        .unwrap();
    assert_eq!(ids(gmail_row), vec![gmail_sent.id.to_string()]);
}

#[tokio::test]
async fn a_role_view_never_falls_back_to_the_whole_thread() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let thread = ThreadId::new();
    let mut unlabelled = envelope(&world.imap, &thread, "Not sent", 5);
    unlabelled.label_provider_ids = vec!["INBOX".into()];
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![unlabelled.clone()],
        vec![thread_of(&world.imap, &[&unlabelled])],
        Vec::new(),
    )
    .await;
    let sent_label = world.gmail_label("SENT").id.clone();
    let json = get_json(
        addr,
        &format!("lens_kind=label&label_id={sent_label}&view=threads"),
    )
    .await;
    assert!(rows(&json).is_empty());
}

#[tokio::test]
async fn scoped_label_thread_cannot_target_messages_that_left_the_label() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let mut moved = envelope(&world.gmail, &ThreadId::new(), "Moved", 0);
    moved.label_provider_ids = vec!["SENT".into()];
    let thread = thread_of(&world.gmail, &[&moved]);
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![moved],
        vec![thread],
        Vec::new(),
    )
    .await;
    let query = format!("lens_kind=inbox&view=threads&account={}", world.gmail);
    assert!(rows(&get_json(addr, &query).await).is_empty());
}

fn ids(values: &[&Envelope]) -> serde_json::Value {
    json!(values.iter().map(|e| e.id.to_string()).collect::<Vec<_>>())
}

#[tokio::test]
async fn a_search_row_covers_its_whole_conversation_but_not_what_search_leaves_out() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let thread = ThreadId::new();
    let first = envelope(&world.gmail, &thread, "The match", 50);
    let mut reply = envelope(&world.gmail, &thread, "Re: later", 40);
    reply.flags.remove(mxr_core::MessageFlags::READ);
    reply.flags.insert(mxr_core::MessageFlags::STARRED);
    let mut trashed = envelope(&world.gmail, &thread, "Re: gone", 30);
    trashed.flags.insert(mxr_core::MessageFlags::TRASH);
    let junk_thread = ThreadId::new();
    let kept = envelope(&world.imap, &junk_thread, "Kept", 20);
    let mut junk = envelope(&world.imap, &junk_thread, "Junk match", 10);
    junk.label_provider_ids = vec!["Junk".into()];
    let threads = vec![
        thread_of(&world.gmail, &[&first, &reply, &trashed]),
        thread_of(&world.imap, &[&kept, &junk]),
    ];
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![
            first.clone(),
            reply.clone(),
            trashed.clone(),
            kept.clone(),
            junk.clone(),
        ],
        threads,
        Vec::new(),
    )
    .await;

    let json = get_path(addr, "search?q=match&scope=threads").await;
    let rows = search_rows(&json);
    assert_eq!(rows.len(), 2);
    let row = &rows[0];
    assert_eq!(row["kind"], "thread");
    assert_eq!(row["id"], first.id.to_string());
    assert_eq!(row["message_ids"], ids(&[&first, &reply]));
    assert_eq!(
        row["message_count"], 2,
        "the count is what an action covers"
    );
    assert_eq!(row["unread"], true);
    assert_eq!(row["starred_message_ids"], ids(&[&reply]));
    assert_eq!(rows[1]["message_ids"], ids(&[&junk]));

    let json = get_path(addr, "search?q=match&scope=messages").await;
    let row = &search_rows(&json)[0];
    assert_eq!(row["kind"], "message");
    assert!(row.get("message_ids").is_none(), "{row}");
}

#[tokio::test]
async fn a_search_row_covers_every_place_a_match_sits_and_no_draft_beside_mail() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let thread = ThreadId::new();
    let mut trashed = envelope(&world.gmail, &thread, "A match in the trash", 50);
    trashed.flags.insert(mxr_core::MessageFlags::TRASH);
    let inbox = envelope(&world.gmail, &thread, "A match in the Inbox", 40);
    let reply = envelope(&world.gmail, &thread, "Re: later", 30);
    let mut draft = envelope(&world.gmail, &thread, "Re: A match, unsent", 20);
    draft.flags.insert(mxr_core::MessageFlags::DRAFT);
    let mut found_draft = envelope(&world.gmail, &ThreadId::new(), "A match I am writing", 10);
    found_draft.flags.insert(mxr_core::MessageFlags::DRAFT);
    let threads = vec![
        thread_of(&world.gmail, &[&trashed, &inbox, &reply, &draft]),
        thread_of(&world.gmail, &[&found_draft]),
    ];
    let everything = vec![
        trashed.clone(),
        inbox.clone(),
        reply.clone(),
        draft,
        found_draft.clone(),
    ];
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        everything,
        threads,
        Vec::new(),
    )
    .await;

    let json = get_path(addr, "search?q=match&scope=threads").await;
    let rows = search_rows(&json);
    assert_eq!(json["total"], 2);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], trashed.id.to_string());
    assert_eq!(rows[0]["message_ids"], ids(&[&trashed, &inbox, &reply]));
    assert_eq!(rows[1]["message_ids"], ids(&[&found_draft]));
}

#[tokio::test]
async fn a_search_row_covers_only_its_matches_when_the_labels_are_unknown() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let unanswered = AccountId::new();
    let thread = ThreadId::new();
    let found = envelope(&unanswered, &thread, "The match", 20);
    let mut trashed_by_label = envelope(&unanswered, &thread, "Re: gone", 10);
    trashed_by_label.label_provider_ids = vec!["TRASH".into()];
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![found.clone(), trashed_by_label.clone()],
        vec![thread_of(&unanswered, &[&found, &trashed_by_label])],
        Vec::new(),
    )
    .await;

    let json = get_path(addr, "search?q=match&scope=threads").await;
    assert_eq!(search_rows(&json)[0]["message_ids"], ids(&[&found]));
}

#[tokio::test]
async fn a_saved_search_pages_past_its_first_page() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let found = envelope(&world.gmail, &ThreadId::new(), "The match", 5);
    let seen = Seen::default();
    let (_ipc, addr) = serve_world_recording(
        temp.path().join("mxr.sock"),
        &world,
        vec![found.clone()],
        vec![thread_of(&world.gmail, &[&found])],
        Vec::new(),
        Some(seen.clone()),
    )
    .await;

    let page = |offset: u32| {
        format!(
            "lens_kind=saved_search&saved_search=Receipts&view=threads&limit=150&offset={offset}"
        )
    };
    let first = get_json(addr, &page(0)).await;
    assert_eq!(first["mailbox"]["has_more"], true);
    assert_eq!(first["mailbox"]["next_offset"], 150);
    let last = get_json(addr, &page(150)).await;
    assert_eq!(last["mailbox"]["has_more"], false);
    let offsets = seen
        .lock()
        .unwrap()
        .iter()
        .filter_map(|request| match request {
            Request::ListThreads {
                saved_search: Some(name),
                offset,
                ..
            } if name == "Receipts" => Some(*offset),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(offsets, [0, 150]);
}

#[tokio::test]
async fn a_search_row_whose_thread_is_unknown_still_covers_its_matches() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let thread = ThreadId::new();
    let mut found = envelope(&world.gmail, &thread, "The match", 5);
    found.flags = MessageFlags::READ;
    let mut older = envelope(&world.gmail, &thread, "An older match", 50);
    older.flags = MessageFlags::empty();
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![found.clone(), older.clone()],
        Vec::new(),
        Vec::new(),
    )
    .await;

    let rows = search_rows(&get_path(addr, "search?q=match&scope=threads").await);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["message_ids"], ids(&[&found, &older]));
    assert_eq!(rows[0]["message_count"], 2);
    assert_eq!(rows[0]["unread"], true);
}

#[tokio::test]
async fn sent_and_all_mail_list_rows_show_recipient_instead_of_own_name() {
    let temp = TempDir::new().unwrap();
    let world = World::new();
    let mut sent = envelope(&world.gmail, &ThreadId::new(), "Quarterly update", 2);
    sent.from = mxr_core::Address {
        name: Some("Alex Demo".into()),
        email: "alex@demo.mxr.local".into(),
    };
    sent.to = vec![mxr_core::Address {
        name: Some("Pat Morgan".into()),
        email: "pat@example.com".into(),
    }];
    sent.flags = MessageFlags::SENT | MessageFlags::READ;
    sent.label_provider_ids = vec!["SENT".into()];
    let (_ipc, addr) = serve_world(
        temp.path().join("mxr.sock"),
        &world,
        vec![sent.clone()],
        vec![thread_of(&world.gmail, &[&sent])],
        Vec::new(),
    )
    .await;

    let all_mail = get_json(addr, "lens_kind=all_mail&view=threads&limit=50&offset=0").await;
    let row = &all_mail["mailbox"]["groups"][0]["rows"][0];
    assert_eq!(row["sender"], "To: Pat Morgan");
    assert_eq!(row["sender_detail"], "pat@example.com");
}

fn search_rows(json: &serde_json::Value) -> Vec<serde_json::Value> {
    json["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["rows"].as_array().unwrap().iter().cloned())
        .collect()
}

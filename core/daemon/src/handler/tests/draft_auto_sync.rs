use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mail_parser::MessageParser;
use mxr_config::SafetyPolicy;
use mxr_core::id::{AccountId, DraftId};
use mxr_core::types::{
    Address, Draft, DraftConflictResolution, DraftContent, DraftIntent, DraftSyncState,
    ReplyHeaders,
};
use mxr_protocol::{ClientKind, IpcMessage, IpcPayload, Request, Response, ResponseData};
use mxr_provider_imap::config::ImapConfig;
use mxr_provider_imap::session::{
    GmailLabelStoreOp, GmailLabelToken, ImapSession, ImapSessionFactory, Result as ImapResult,
};
use mxr_provider_imap::types::{
    FetchedMessage, FolderInfo, ImapCapabilities, MailboxInfo, NamespaceInfo, QresyncInfo,
};
use mxr_provider_imap::ImapProvider;

use crate::handler::{handle_request, process_pending_draft_sync, reconcile_provider_drafts};
use crate::state::AppState;

async fn call_as(state: &Arc<AppState>, source: ClientKind, request: Request) -> Response {
    let msg = IpcMessage {
        expected_workspace: None,
        id: 1,
        source,
        payload: IpcPayload::Request(request),
    };
    let IpcPayload::Response(response) = handle_request(state, &msg).await.payload else {
        panic!("expected response payload");
    };
    response
}

async fn call(state: &Arc<AppState>, request: Request) -> Response {
    call_as(state, ClientKind::Cli, request).await
}

fn expect_draft(response: Response) -> Draft {
    match response {
        Response::Ok {
            data: ResponseData::Draft { draft },
        } => draft,
        other => panic!("expected draft response, got {other:?}"),
    }
}

fn expect_sync_status(response: Response) -> mxr_core::DraftSyncInfo {
    match response {
        Response::Ok {
            data: ResponseData::DraftSyncStatus { status },
        } => status,
        other => panic!("expected draft sync status response, got {other:?}"),
    }
}

#[derive(Clone)]
struct StoredMsg {
    uid: u32,
    flags: Vec<String>,
    body: Vec<u8>,
}

struct MailboxState {
    special_use: Option<String>,
    uid_validity: u32,
    next_uid: u32,
    messages: BTreeMap<u32, StoredMsg>,
}

struct FakeImapState {
    mailboxes: HashMap<String, MailboxState>,
    fail_all: AtomicBool,
}

struct FakeImapFactory {
    state: Arc<Mutex<FakeImapState>>,
}

impl FakeImapFactory {
    fn new() -> Self {
        let mut mailboxes = HashMap::new();
        mailboxes.insert(
            "INBOX".to_string(),
            MailboxState {
                special_use: Some("\\Inbox".to_string()),
                uid_validity: 10,
                next_uid: 1,
                messages: BTreeMap::new(),
            },
        );
        mailboxes.insert(
            "Drafts".to_string(),
            MailboxState {
                special_use: Some("\\Drafts".to_string()),
                uid_validity: 100,
                next_uid: 1,
                messages: BTreeMap::new(),
            },
        );
        mailboxes.insert(
            "Sent Messages".to_string(),
            MailboxState {
                special_use: Some("\\Sent".to_string()),
                uid_validity: 200,
                next_uid: 1,
                messages: BTreeMap::new(),
            },
        );
        Self {
            state: Arc::new(Mutex::new(FakeImapState {
                mailboxes,
                fail_all: AtomicBool::new(false),
            })),
        }
    }

    fn set_offline(&self, offline: bool) {
        self.state
            .lock()
            .unwrap()
            .fail_all
            .store(offline, Ordering::SeqCst);
    }

    fn drafts(&self) -> Vec<(u32, Vec<String>, Vec<u8>)> {
        self.state
            .lock()
            .unwrap()
            .mailboxes
            .get("Drafts")
            .unwrap()
            .messages
            .values()
            .map(|m| (m.uid, m.flags.clone(), m.body.clone()))
            .collect()
    }

    fn apple_mail_edit_draft(&self, new_rfc822: Vec<u8>) -> u32 {
        let mut state = self.state.lock().unwrap();
        let mb = state.mailboxes.get_mut("Drafts").unwrap();
        mb.messages.clear();
        let uid = mb.next_uid;
        mb.next_uid += 1;
        mb.messages.insert(
            uid,
            StoredMsg {
                uid,
                flags: vec!["\\Draft".into(), "\\Seen".into()],
                body: new_rfc822,
            },
        );
        uid
    }

    fn reset_drafts_uid_validity(&self, new_validity: u32) {
        let mut state = self.state.lock().unwrap();
        let mb = state.mailboxes.get_mut("Drafts").unwrap();
        mb.uid_validity = new_validity;
        let existing: Vec<StoredMsg> = mb.messages.values().cloned().collect();
        mb.messages.clear();
        mb.next_uid = 1;
        for mut msg in existing {
            msg.uid = mb.next_uid;
            mb.next_uid += 1;
            mb.messages.insert(msg.uid, msg);
        }
    }

    fn apple_mail_send_draft(&self, sent_rfc822: Vec<u8>) {
        let mut state = self.state.lock().unwrap();
        state.mailboxes.get_mut("Drafts").unwrap().messages.clear();
        let sent = state.mailboxes.get_mut("Sent Messages").unwrap();
        let uid = sent.next_uid;
        sent.next_uid += 1;
        sent.messages.insert(
            uid,
            StoredMsg {
                uid,
                flags: vec!["\\Seen".into()],
                body: sent_rfc822,
            },
        );
    }

    fn apple_mail_delete_draft(&self) {
        self.state
            .lock()
            .unwrap()
            .mailboxes
            .get_mut("Drafts")
            .unwrap()
            .messages
            .clear();
    }

    fn remove_sent_mailbox(&self) {
        self.state.lock().unwrap().mailboxes.remove("Sent Messages");
    }
}

struct FakeImapSession {
    state: Arc<Mutex<FakeImapState>>,
    selected: Option<String>,
}

fn header_contains(body: &[u8], header_name: &str, needle: &str) -> bool {
    let text = String::from_utf8_lossy(body);
    let block = text.split("\r\n\r\n").next().unwrap_or(&text);
    let prefix = format!("{}:", header_name.to_ascii_lowercase());
    let needle = needle.to_ascii_lowercase();
    block.lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.starts_with(&prefix) && lower.contains(&needle)
    })
}

fn parse_uids(uid_set: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for part in uid_set.split(',') {
        if let Some((s, e)) = part.split_once(':') {
            let s: u32 = s.parse().unwrap_or(0);
            let e: u32 = e.parse().unwrap_or(s);
            for uid in s..=e {
                out.push(uid);
            }
        } else if let Ok(uid) = part.parse::<u32>() {
            out.push(uid);
        }
    }
    out
}

#[async_trait]
impl ImapSession for FakeImapSession {
    async fn capabilities(&mut self) -> ImapResult<ImapCapabilities> {
        Ok(ImapCapabilities {
            uidplus: true,
            ..Default::default()
        })
    }

    async fn enable(&mut self, _capabilities: &[&str]) -> ImapResult<()> {
        Ok(())
    }

    async fn namespace(&mut self) -> ImapResult<Option<NamespaceInfo>> {
        Ok(None)
    }

    async fn select(&mut self, mailbox: &str) -> ImapResult<MailboxInfo> {
        self.selected = Some(mailbox.to_string());
        let state = self.state.lock().unwrap();
        let mb = state.mailboxes.get(mailbox).unwrap();
        Ok(MailboxInfo {
            uid_validity: mb.uid_validity,
            uid_next: mb.next_uid,
            exists: mb.messages.len() as u32,
            highest_modseq: None,
        })
    }

    async fn select_qresync(
        &mut self,
        mailbox: &str,
        _uid_validity: u32,
        _highest_modseq: u64,
        _known_uids: &str,
    ) -> ImapResult<QresyncInfo> {
        let mailbox = self.select(mailbox).await?;
        Ok(QresyncInfo {
            mailbox,
            vanished: Vec::new(),
            changed: Vec::new(),
        })
    }

    async fn uid_fetch(&mut self, uid_set: &str, _query: &str) -> ImapResult<Vec<FetchedMessage>> {
        let mailbox = self.selected.clone().unwrap();
        let state = self.state.lock().unwrap();
        let mb = state.mailboxes.get(&mailbox).unwrap();
        let mut out = Vec::new();
        for uid in parse_uids(uid_set) {
            if let Some(msg) = mb.messages.get(&uid) {
                out.push(FetchedMessage {
                    uid: msg.uid,
                    flags: msg.flags.clone(),
                    envelope: None,
                    body: Some(msg.body.clone()),
                    header: Some(msg.body.clone()),
                    size: Some(msg.body.len() as u32),
                    internal_date: None,
                    gmail_labels: Vec::new(),
                    gmail_msg_id: None,
                    gmail_thread_id: None,
                });
            }
        }
        Ok(out)
    }

    async fn uid_search(&mut self, query: &str) -> ImapResult<Vec<u32>> {
        let mailbox = self.selected.clone().unwrap();
        let state = self.state.lock().unwrap();
        let mb = state.mailboxes.get(&mailbox).unwrap();
        let not_deleted = query.contains("NOT DELETED");
        if let Some(rest) = query.split("HEADER ").nth(1) {
            let (header_name, val) = rest.split_once(' ').unwrap();
            let needle = val.trim().trim_matches('"');
            return Ok(mb
                .messages
                .values()
                .filter(|msg| {
                    (!not_deleted || !msg.flags.iter().any(|f| f == "\\Deleted"))
                        && header_contains(&msg.body, header_name, needle)
                })
                .map(|msg| msg.uid)
                .collect());
        }
        Ok(mb
            .messages
            .values()
            .filter(|msg| !not_deleted || !msg.flags.iter().any(|f| f == "\\Deleted"))
            .map(|msg| msg.uid)
            .collect())
    }

    async fn uid_store(&mut self, uid_set: &str, flags: &str) -> ImapResult<()> {
        let mailbox = self.selected.clone().unwrap();
        let mut state = self.state.lock().unwrap();
        let mb = state.mailboxes.get_mut(&mailbox).unwrap();
        for uid in parse_uids(uid_set) {
            if let Some(msg) = mb.messages.get_mut(&uid) {
                if flags.contains("\\Deleted") && !msg.flags.iter().any(|f| f == "\\Deleted") {
                    msg.flags.push("\\Deleted".to_string());
                }
            }
        }
        Ok(())
    }

    async fn uid_store_gmail_labels(
        &mut self,
        _uid_set: &str,
        _op: GmailLabelStoreOp,
        _labels: &[GmailLabelToken],
    ) -> ImapResult<()> {
        Ok(())
    }

    async fn uid_copy(&mut self, _uid_set: &str, _mailbox: &str) -> ImapResult<()> {
        Ok(())
    }

    async fn uid_move(&mut self, _uid_set: &str, _mailbox: &str) -> ImapResult<()> {
        Ok(())
    }

    async fn uid_append(
        &mut self,
        mailbox: &str,
        flags: &[&str],
        body: &[u8],
    ) -> ImapResult<Option<u32>> {
        let mut state = self.state.lock().unwrap();
        let mb = state.mailboxes.get_mut(mailbox).unwrap();
        let uid = mb.next_uid;
        mb.next_uid += 1;
        mb.messages.insert(
            uid,
            StoredMsg {
                uid,
                flags: flags.iter().map(|s| (*s).to_string()).collect(),
                body: body.to_vec(),
            },
        );
        Ok(None)
    }

    async fn uid_expunge(&mut self, uid_set: &str) -> ImapResult<()> {
        let mailbox = self.selected.clone().unwrap();
        let mut state = self.state.lock().unwrap();
        let targets = parse_uids(uid_set);
        let mb = state.mailboxes.get_mut(&mailbox).unwrap();
        mb.messages.retain(|uid, msg| {
            !(targets.contains(uid) && msg.flags.iter().any(|f| f == "\\Deleted"))
        });
        Ok(())
    }

    async fn expunge(&mut self) -> ImapResult<()> {
        let mailbox = self.selected.clone().unwrap();
        let mut state = self.state.lock().unwrap();
        let mb = state.mailboxes.get_mut(&mailbox).unwrap();
        mb.messages
            .retain(|_, msg| !msg.flags.iter().any(|f| f == "\\Deleted"));
        Ok(())
    }

    async fn list_folders(&mut self) -> ImapResult<Vec<FolderInfo>> {
        let state = self.state.lock().unwrap();
        Ok(state
            .mailboxes
            .iter()
            .map(|(name, mb)| FolderInfo {
                name: name.clone(),
                special_use: mb.special_use.clone(),
                delimiter: Some("/".to_string()),
                unread_count: Some(0),
                total_count: Some(mb.messages.len() as u32),
                uid_validity: Some(mb.uid_validity),
                uid_next: Some(mb.next_uid),
                highest_modseq: None,
                namespace_prefix: None,
            })
            .collect())
    }

    async fn create_mailbox(&mut self, _mailbox: &str) -> ImapResult<()> {
        Ok(())
    }

    async fn rename_mailbox(&mut self, _old: &str, _new: &str) -> ImapResult<()> {
        Ok(())
    }

    async fn delete_mailbox(&mut self, _mailbox: &str) -> ImapResult<()> {
        Ok(())
    }

    async fn logout(&mut self) -> ImapResult<()> {
        Ok(())
    }
}

#[async_trait]
impl ImapSessionFactory for FakeImapFactory {
    async fn create_session(&self) -> ImapResult<Box<dyn ImapSession>> {
        if self.state.lock().unwrap().fail_all.load(Ordering::SeqCst) {
            return Err(mxr_provider_imap::error::ImapProviderError::Connection(
                "offline".to_string(),
            ));
        }
        Ok(Box::new(FakeImapSession {
            state: self.state.clone(),
            selected: None,
        }))
    }
}

async fn setup_imap_state(
    send_provider: Option<Arc<dyn mxr_core::MailSendProvider>>,
) -> (Arc<AppState>, Arc<FakeImapFactory>, AccountId) {
    setup_imap_state_with_account(AccountId::new(), send_provider).await
}

async fn setup_imap_state_with_account(
    account_id: AccountId,
    send_provider: Option<Arc<dyn mxr_core::MailSendProvider>>,
) -> (Arc<AppState>, Arc<FakeImapFactory>, AccountId) {
    let mut account = crate::test_fixtures::test_account_with_id(account_id.clone());
    account.email = "bk@icloud.com".to_string();
    let factory = Arc::new(FakeImapFactory::new());
    struct Wrapper(Arc<FakeImapFactory>);
    #[async_trait]
    impl ImapSessionFactory for Wrapper {
        async fn create_session(&self) -> ImapResult<Box<dyn ImapSession>> {
            self.0.create_session().await
        }
    }
    let imap = Arc::new(ImapProvider::with_session_factory(
        account_id.clone(),
        ImapConfig::new(
            "imap.mail.me.com".to_string(),
            993,
            "bk@icloud.com".to_string(),
            "test-password".to_string(),
            true,
            true,
        ),
        Box::new(Wrapper(factory.clone())),
    ));
    let state = Arc::new(
        AppState::in_memory_with_sync_provider(account, imap, send_provider)
            .await
            .unwrap(),
    );
    (state, factory, account_id)
}

fn make_draft(account_id: AccountId, subject: &str, body: &str) -> Draft {
    let now = chrono::Utc::now();
    Draft {
        revision: None,
        id: DraftId::new(),
        account_id,
        from: None,
        reply_headers: None,
        intent: DraftIntent::New,
        to: vec![Address {
            name: Some("Alice".into()),
            email: "alice@example.com".into(),
        }],
        cc: vec![],
        bcc: vec![],
        subject: subject.into(),
        content: DraftContent::markdown(body),
        attachments: vec![],
        managed_attachments: None,
        inline_assets: vec![],
        created_at: now,
        updated_at: now,
        inline_calendar_reply: None,
    }
}

#[tokio::test]
async fn imap_icloud_auto_sync_preserves_recipients_reply_headers_attachments_and_dedupes_revisions(
) {
    let (state, imap, account_id) = setup_imap_state(None).await;
    let temp = tempfile::tempdir().unwrap();
    let attachment_path = temp.path().join("proposal.txt");
    std::fs::write(&attachment_path, b"attachment-payload-bytes").unwrap();

    let mut draft = make_draft(account_id.clone(), "Q4 Plan", "Initial body");
    draft.cc = vec![Address {
        name: Some("Bob".into()),
        email: "bob@example.com".into(),
    }];
    draft.bcc = vec![Address {
        name: Some("Hidden".into()),
        email: "bcc@example.com".into(),
    }];
    draft.reply_headers = Some(ReplyHeaders {
        in_reply_to: "<parent-msg@example.com>".into(),
        references: vec!["<root-msg@example.com>".into()],
        thread_id: None,
    });
    draft.attachments = vec![attachment_path];

    let saved = expect_draft(call(&state, Request::SaveDraft { draft }).await);
    let status = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(status.state, DraftSyncState::Syncing);
    assert!(imap.drafts().is_empty());

    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let synced_status = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(synced_status.state, DraftSyncState::Synced);
    assert!(synced_status.provider_draft_id.is_some());

    let remote_v1 = imap.drafts();
    assert_eq!(remote_v1.len(), 1);
    assert!(remote_v1[0].1.iter().any(|f| f == "\\Draft"));
    let parsed_v1 = MessageParser::default().parse(&remote_v1[0].2).unwrap();
    assert_eq!(parsed_v1.subject(), Some("Q4 Plan"));
    assert_eq!(parsed_v1.attachments().count(), 1);
    assert_eq!(
        parsed_v1.attachments().next().unwrap().decoded().as_ref(),
        b"attachment-payload-bytes"
    );
    assert_eq!(
        parsed_v1
            .bcc()
            .unwrap()
            .mailboxes()
            .filter_map(|a| a.address())
            .collect::<Vec<_>>(),
        vec!["bcc@example.com"]
    );
    let raw_v1 = String::from_utf8_lossy(&remote_v1[0].2);
    assert!(raw_v1.contains("In-Reply-To: <parent-msg@example.com>"));

    let mut current = saved;
    for index in 2..=4 {
        current.subject = format!("Q4 Plan v{index}");
        current.content = DraftContent::markdown(format!("Revision body {index}"));
        current.updated_at = chrono::Utc::now();
        current = expect_draft(call(&state, Request::UpdateDraft { draft: current }).await);
        assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    }

    let remote_final = imap.drafts();
    assert_eq!(remote_final.len(), 1);
    let parsed_final = MessageParser::default().parse(&remote_final[0].2).unwrap();
    assert_eq!(parsed_final.subject(), Some("Q4 Plan v4"));
    assert!(parsed_final
        .body_text(0)
        .unwrap()
        .contains("Revision body 4"));
    assert_eq!(
        parsed_final
            .attachments()
            .next()
            .unwrap()
            .decoded()
            .as_ref(),
        b"attachment-payload-bytes"
    );
}

#[tokio::test]
async fn gmail_auto_sync_links_and_updates_without_manual_push_and_preserves_explicit_push() {
    use wiremock::{
        matchers::{method, path, query_param},
        Mock, MockServer, ResponseTemplate,
    };

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/drafts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "gmail-draft-1",
            "message": { "id": "gmail-rev-1" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/drafts/gmail-draft-1"))
        .and(query_param("format", "minimal"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": { "id": "gmail-rev-1" }
        })))
        .up_to_n_times(2)
        .with_priority(1)
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/drafts/gmail-draft-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "gmail-draft-1",
            "message": { "id": "gmail-rev-2" }
        })))
        .up_to_n_times(1)
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/drafts/gmail-draft-1"))
        .and(query_param("format", "minimal"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "message": { "id": "gmail-rev-2" }
        })))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/drafts/gmail-draft-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "gmail-draft-1",
            "message": { "id": "gmail-rev-3" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let account_id = AccountId::new();
    let account = crate::test_fixtures::test_account_with_id(account_id.clone());
    let client = mxr_provider_gmail::client::GmailClient::new(
        mxr_provider_gmail::auth::GmailAuth::for_test_token("synthetic-token"),
    )
    .with_base_url(server.uri());
    let gmail = Arc::new(mxr_provider_gmail::GmailProvider::new(
        account_id.clone(),
        client,
    ));
    let state = Arc::new(
        AppState::in_memory_with_sync_provider(account, gmail.clone(), Some(gmail))
            .await
            .unwrap(),
    );

    let draft = make_draft(account_id.clone(), "Gmail auto draft", "First version");
    let saved = expect_draft(call(&state, Request::SaveDraft { draft }).await);
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let status = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(status.state, DraftSyncState::Synced);
    assert_eq!(status.provider_draft_id.as_deref(), Some("gmail-draft-1"));
    assert_eq!(
        status.provider_draft_revision.as_deref(),
        Some("gmail-rev-1")
    );

    let mut edited = saved;
    edited.subject = "Gmail auto draft v2".into();
    edited.updated_at = chrono::Utc::now();
    let edited = expect_draft(call(&state, Request::UpdateDraft { draft: edited }).await);
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let after_auto_update = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: edited.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(after_auto_update.state, DraftSyncState::Synced);
    assert_eq!(
        after_auto_update.provider_draft_revision.as_deref(),
        Some("gmail-rev-2")
    );

    let mut edited_v3 = edited;
    edited_v3.subject = "Gmail explicit push v3".into();
    edited_v3.updated_at = chrono::Utc::now();
    let edited_v3 = expect_draft(call(&state, Request::UpdateDraft { draft: edited_v3 }).await);
    let pushed = expect_draft(
        call(
            &state,
            Request::SaveDraftToServer {
                draft: edited_v3.clone(),
            },
        )
        .await,
    );
    assert_eq!(pushed.id, edited_v3.id);
    let after_push = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: pushed.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(after_push.state, DraftSyncState::Synced);
    assert_eq!(
        after_push.provider_draft_revision.as_deref(),
        Some("gmail-rev-3")
    );
    server.verify().await;
}

#[tokio::test]
async fn imap_reconciles_remote_edits_uidvalidity_reset_and_resolves_conflicts() {
    let (state, imap, account_id) = setup_imap_state(None).await;
    let draft = make_draft(account_id.clone(), "Shared note", "Base body");
    let saved = expect_draft(call(&state, Request::SaveDraft { draft }).await);
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let msg_id = state
        .store
        .get_draft_message_id_header(&saved.id)
        .await
        .unwrap()
        .unwrap();

    imap.reset_drafts_uid_validity(999);
    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    let after_reset = expect_draft(
        call(
            &state,
            Request::GetDraft {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(after_reset.revision, Some(1));
    assert_eq!(
        expect_sync_status(
            call(
                &state,
                Request::GetDraftSyncStatus {
                    draft_id: saved.id.clone(),
                },
            )
            .await,
        )
        .state,
        DraftSyncState::Synced
    );

    let apple_clean_edit = format!(
        "From: bk@icloud.com\r\nTo: alice@example.com\r\nSubject: Edited on Mac\r\nMessage-ID: {msg_id}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nClean Apple Mail body"
    )
    .into_bytes();
    imap.apple_mail_edit_draft(apple_clean_edit);
    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    let pulled = expect_draft(
        call(
            &state,
            Request::GetDraft {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(pulled.subject, "Edited on Mac");
    assert_eq!(pulled.content.analysis_text(), "Clean Apple Mail body");
    assert_eq!(pulled.revision, Some(2));

    let mut local_edit = pulled.clone();
    local_edit.subject = "Edited on Linux offline".into();
    local_edit.content = DraftContent::markdown("Local offline edit");
    local_edit.updated_at = chrono::Utc::now();
    let local_edit = expect_draft(call(&state, Request::UpdateDraft { draft: local_edit }).await);

    let apple_concurrent_edit = format!(
        "From: bk@icloud.com\r\nTo: alice@example.com\r\nSubject: Concurrent Mac edit\r\nMessage-ID: {msg_id}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nMac concurrent body"
    )
    .into_bytes();
    imap.apple_mail_edit_draft(apple_concurrent_edit);

    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    let conflict_status = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: local_edit.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(conflict_status.state, DraftSyncState::Conflicted);
    assert_eq!(
        conflict_status
            .conflict
            .as_ref()
            .and_then(|c| c.subject.as_deref()),
        Some("Concurrent Mac edit")
    );

    let still_local = expect_draft(
        call(
            &state,
            Request::GetDraft {
                draft_id: local_edit.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(still_local.subject, "Edited on Linux offline");

    let send_blocked = call(
        &state,
        Request::SendStoredDraft {
            draft_id: local_edit.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&still_local)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(matches!(send_blocked, Response::Error { .. }));

    let resolved_remote = expect_draft(
        call(
            &state,
            Request::ResolveDraftConflict {
                draft_id: local_edit.id.clone(),
                resolution: DraftConflictResolution::KeepRemote,
                expected_revision: still_local.revision,
            },
        )
        .await,
    );
    assert_eq!(resolved_remote.subject, "Concurrent Mac edit");
    assert_eq!(
        resolved_remote.content.analysis_text(),
        "Mac concurrent body"
    );
    assert_eq!(
        expect_sync_status(
            call(
                &state,
                Request::GetDraftSyncStatus {
                    draft_id: resolved_remote.id.clone(),
                },
            )
            .await,
        )
        .state,
        DraftSyncState::Synced
    );

    let mut local_edit_2 = resolved_remote.clone();
    local_edit_2.subject = "Keep local wins".into();
    local_edit_2.updated_at = chrono::Utc::now();
    let local_edit_2 = expect_draft(
        call(
            &state,
            Request::UpdateDraft {
                draft: local_edit_2,
            },
        )
        .await,
    );
    let apple_edit_2 = format!(
        "From: bk@icloud.com\r\nTo: alice@example.com\r\nSubject: Remote loses\r\nMessage-ID: {msg_id}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nRemote body 2"
    )
    .into_bytes();
    imap.apple_mail_edit_draft(apple_edit_2);
    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    let resolved_local = expect_draft(
        call(
            &state,
            Request::ResolveDraftConflict {
                draft_id: local_edit_2.id.clone(),
                resolution: DraftConflictResolution::KeepLocal,
                expected_revision: local_edit_2.revision,
            },
        )
        .await,
    );
    assert_eq!(resolved_local.subject, "Keep local wins");
    assert_eq!(
        expect_sync_status(
            call(
                &state,
                Request::GetDraftSyncStatus {
                    draft_id: resolved_local.id.clone(),
                },
            )
            .await,
        )
        .state,
        DraftSyncState::Synced
    );
    let remote_after = imap.drafts();
    assert_eq!(remote_after.len(), 1);
    assert_eq!(
        MessageParser::default()
            .parse(&remote_after[0].2)
            .unwrap()
            .subject(),
        Some("Keep local wins")
    );
}

#[tokio::test]
async fn offline_retry_discard_and_send_reconcile_without_duplicates_or_double_send() {
    let fake_send = Arc::new(mxr_provider_fake::FakeProvider::new(AccountId::new()));
    let (state, imap, account_id) = setup_imap_state(Some(fake_send.clone())).await;

    imap.set_offline(true);
    let draft = make_draft(account_id.clone(), "Offline draft", "Written on train");
    let saved = expect_draft(call(&state, Request::SaveDraft { draft }).await);
    let _ = process_pending_draft_sync(&state, false).await;
    let failed_status = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(failed_status.state, DraftSyncState::Failed);
    assert!(failed_status.sync_error.is_some());

    imap.set_offline(false);
    let retried = expect_sync_status(
        call(
            &state,
            Request::RetryDraftSync {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(retried.state, DraftSyncState::Synced);
    assert_eq!(imap.drafts().len(), 1);

    let send_resp = call(
        &state,
        Request::SendStoredDraft {
            draft_id: saved.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&saved)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(
        matches!(
            send_resp,
            Response::Ok {
                data: ResponseData::SendReceipt { .. }
            }
        ),
        "{send_resp:?}"
    );
    assert!(imap.drafts().is_empty());

    let discard_draft = expect_draft(
        call(
            &state,
            Request::SaveDraft {
                draft: make_draft(account_id.clone(), "Discard offline", "Bye"),
            },
        )
        .await,
    );
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    assert_eq!(imap.drafts().len(), 1);

    imap.set_offline(true);
    let del_resp = call(
        &state,
        Request::DeleteDraft {
            draft_id: discard_draft.id.clone(),
            expected_revision: discard_draft.revision,
        },
    )
    .await;
    assert!(matches!(
        del_resp,
        Response::Ok {
            data: ResponseData::Ack
        }
    ));
    assert!(state
        .store
        .get_draft(&discard_draft.id)
        .await
        .unwrap()
        .is_none());

    imap.set_offline(false);
    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    assert!(imap.drafts().is_empty());
    assert!(state
        .store
        .get_draft(&discard_draft.id)
        .await
        .unwrap()
        .is_none());

    let remote_sent_draft = expect_draft(
        call(
            &state,
            Request::SaveDraft {
                draft: make_draft(account_id.clone(), "Sent in Apple Mail", "Version 1"),
            },
        )
        .await,
    );
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let msg_id = state
        .store
        .get_draft_message_id_header(&remote_sent_draft.id)
        .await
        .unwrap()
        .unwrap();

    let mut local_offline_edit = remote_sent_draft.clone();
    local_offline_edit.content = DraftContent::markdown("Offline tweak after Mac sent it");
    local_offline_edit.updated_at = chrono::Utc::now();
    let local_offline_edit = expect_draft(
        call(
            &state,
            Request::UpdateDraft {
                draft: local_offline_edit,
            },
        )
        .await,
    );

    let sent_mime = format!(
        "From: bk@icloud.com\r\nTo: alice@example.com\r\nSubject: Sent in Apple Mail\r\nMessage-ID: {msg_id}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nVersion 1"
    )
    .into_bytes();
    imap.apple_mail_send_draft(sent_mime);
    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    let sent_conflict = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: local_offline_edit.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(sent_conflict.state, DraftSyncState::Conflicted);
    assert!(sent_conflict.conflict.as_ref().unwrap().remote_sent);
    assert!(imap.drafts().is_empty());

    let double_send = call(
        &state,
        Request::SendStoredDraft {
            draft_id: local_offline_edit.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&local_offline_edit)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(matches!(double_send, Response::Error { .. }));

    let clean_remote_delete = expect_draft(
        call(
            &state,
            Request::SaveDraft {
                draft: make_draft(account_id.clone(), "Deleted on Mac", "Clean"),
            },
        )
        .await,
    );
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    imap.apple_mail_delete_draft();
    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        1
    );
    assert!(state
        .store
        .get_draft(&clean_remote_delete.id)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn dry_run_and_send_permission_separation_hold_for_draft_sync() {
    let (state, imap, account_id) = setup_imap_state(None).await;

    state
        .mutate_config(|cfg| {
            cfg.general.safety_policy = SafetyPolicy::DraftOnly;
            cfg.agent_surfaces.profiles.insert(
                "agent".to_string(),
                mxr_config::AgentProfileConfig {
                    safety_policy: SafetyPolicy::DraftOnly,
                    allow_send: false,
                    allow_destructive: false,
                    allowed_destructive_actions: Vec::new(),
                    allowed_accounts: vec![account_id.as_str()],
                },
            );
        })
        .await
        .unwrap();

    let candidate = make_draft(account_id.clone(), "Preview only", "Never saved");
    let save = Request::SaveDraftToServer {
        draft: candidate.clone(),
    };
    assert!(crate::handler::enforce_safety_policy(SafetyPolicy::DraftOnly, &save).is_ok());
    assert!(crate::handler::enforce_safety_policy(SafetyPolicy::ReadOnly, &save).is_err());
    let preview = call(
        &state,
        Request::PreviewDraft {
            draft: candidate.clone(),
            context: Default::default(),
            pending_attachments: Vec::new(),
        },
    )
    .await;
    assert!(
        matches!(
            preview,
            Response::Ok {
                data: ResponseData::DraftPreview { .. }
            }
        ),
        "{preview:?}"
    );
    assert!(state
        .store
        .list_drafts(&account_id)
        .await
        .unwrap()
        .is_empty());
    assert!(imap.drafts().is_empty());

    let agent_saved = expect_draft(
        call_as(
            &state,
            ClientKind::Agent,
            Request::SaveDraft {
                draft: make_draft(account_id.clone(), "Agent draft", "Prepared for Apple Mail"),
            },
        )
        .await,
    );
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    assert_eq!(imap.drafts().len(), 1);

    let agent_send = call_as(
        &state,
        ClientKind::Agent,
        Request::SendStoredDraft {
            draft_id: agent_saved.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&agent_saved)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(matches!(agent_send, Response::Error { .. }));

    let accounts_resp = call(&state, Request::ListAccounts).await;
    let Response::Ok {
        data: ResponseData::Accounts { accounts },
    } = accounts_resp
    else {
        panic!("expected accounts response");
    };
    let imap_account = accounts
        .iter()
        .find(|a| a.account_id == account_id)
        .unwrap();
    assert!(imap_account.capabilities.supports_server_drafts);
    assert!(!imap_account.capabilities.supports_send);
}

#[tokio::test]
async fn ephemeral_send_only_fake_provider_does_not_auto_link_unpushed_drafts() {
    let state = Arc::new(AppState::in_memory().await.unwrap());
    let account_id = state.default_provider().account_id().clone();
    let draft = make_draft(account_id.clone(), "Demo reply", "Written before restart");
    let saved = expect_draft(call(&state, Request::SaveDraft { draft }).await);

    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 0);
    let status = expect_sync_status(
        call(
            &state,
            Request::GetDraftSyncStatus {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(status.state, DraftSyncState::LocalOnly);
    assert!(status.provider_draft_id.is_none());

    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    let still_present = expect_draft(
        call(
            &state,
            Request::GetDraft {
                draft_id: saved.id.clone(),
            },
        )
        .await,
    );
    assert_eq!(still_present.id, saved.id);
}

#[tokio::test]
async fn save_and_edit_persist_sync_intent_atomically_and_preserve_conflicted() {
    let (state, imap, account_id) = setup_imap_state(None).await;
    let draft = make_draft(account_id.clone(), "Atomic save", "Body v1");
    let saved = expect_draft(
        call(
            &state,
            Request::SaveDraft {
                draft: draft.clone(),
            },
        )
        .await,
    );

    let record = state
        .store
        .get_draft_sync_record(&saved.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.info.state, DraftSyncState::Syncing);
    assert!(record.message_id_header.is_some());

    let replayed = expect_draft(call(&state, Request::SaveDraft { draft }).await);
    assert_eq!(replayed.id, saved.id);
    assert_eq!(
        state
            .store
            .get_draft_sync_info(&saved.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        DraftSyncState::Syncing
    );

    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    assert_eq!(
        state
            .store
            .get_draft_sync_info(&saved.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        DraftSyncState::Synced
    );

    let mut edited = saved.clone();
    edited.content = DraftContent::markdown("Body v2");
    let updated = expect_draft(call(&state, Request::UpdateDraft { draft: edited }).await);
    assert_eq!(
        state
            .store
            .get_draft_sync_info(&updated.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        DraftSyncState::Syncing
    );

    let msg_id = state
        .store
        .get_draft_message_id_header(&updated.id)
        .await
        .unwrap()
        .unwrap();
    imap.apple_mail_edit_draft(
        format!(
            "From: bk@icloud.com\r\nTo: alice@example.com\r\nSubject: Remote edit\r\nMessage-ID: {msg_id}\r\n\r\nEdited remotely\r\n"
        )
        .into_bytes(),
    );
    assert_eq!(
        reconcile_provider_drafts(&state, &account_id)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        state
            .store
            .get_draft_sync_info(&updated.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        DraftSyncState::Conflicted
    );

    let mut edited_while_conflicted = updated.clone();
    edited_while_conflicted.content = DraftContent::markdown("Body v3");
    let _ = expect_draft(
        call(
            &state,
            Request::UpdateDraft {
                draft: edited_while_conflicted,
            },
        )
        .await,
    );
    assert_eq!(
        state
            .store
            .get_draft_sync_info(&updated.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        DraftSyncState::Conflicted
    );
}

#[tokio::test]
async fn native_send_or_offline_provider_blocks_immediate_and_scheduled_dispatch_without_reconcile()
{
    let account_id = AccountId::new();
    let fake_send = Arc::new(mxr_provider_fake::FakeProvider::new(account_id.clone()));
    let (state, imap, account_id) =
        setup_imap_state_with_account(account_id, Some(fake_send.clone())).await;

    let draft = make_draft(account_id.clone(), "Launch email", "Ready to ship");
    let saved = expect_draft(call(&state, Request::SaveDraft { draft }).await);
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let (_, _, raw) = imap.drafts().pop().unwrap();

    imap.set_offline(true);
    let offline_send = call(
        &state,
        Request::SendStoredDraft {
            draft_id: saved.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&saved)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(matches!(offline_send, Response::Error { .. }));
    assert!(fake_send.sent_drafts().is_empty());
    assert!(state.store.get_draft(&saved.id).await.unwrap().is_some());
    assert_eq!(
        state
            .store
            .get_draft_sync_info(&saved.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        DraftSyncState::Synced
    );

    imap.set_offline(false);
    imap.apple_mail_send_draft(raw);
    let immediate_send = call(
        &state,
        Request::SendStoredDraft {
            draft_id: saved.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&saved)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(matches!(immediate_send, Response::Error { .. }));
    assert!(fake_send.sent_drafts().is_empty());
    let immediate_status = state
        .store
        .get_draft_sync_info(&saved.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(immediate_status.state, DraftSyncState::Conflicted);
    assert!(immediate_status.conflict.as_ref().unwrap().remote_sent);

    let scheduled = expect_draft(
        call(
            &state,
            Request::SaveDraft {
                draft: make_draft(account_id.clone(), "Scheduled note", "Send later"),
            },
        )
        .await,
    );
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let (_, _, scheduled_raw) = imap.drafts().pop().unwrap();
    let past = chrono::Utc::now() - chrono::Duration::seconds(60);
    state
        .store
        .schedule_send(&scheduled.id, past)
        .await
        .unwrap();

    imap.apple_mail_send_draft(scheduled_raw);
    let fired = crate::loops::process_due_scheduled_sends(&state, chrono::Utc::now())
        .await
        .unwrap();
    assert_eq!(fired, 1);
    assert!(fake_send.sent_drafts().is_empty());
    let scheduled_status = state
        .store
        .get_draft_sync_info(&scheduled.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(scheduled_status.state, DraftSyncState::Conflicted);
    assert!(scheduled_status.conflict.as_ref().unwrap().remote_sent);
}

#[tokio::test]
async fn waiting_retried_send_blocks_when_linked_draft_was_sent_natively() {
    let account_id = AccountId::new();
    let fake_send = Arc::new(mxr_provider_fake::FakeProvider::new(account_id.clone()));
    let (state, imap, account_id) =
        setup_imap_state_with_account(account_id, Some(fake_send.clone())).await;

    let saved = expect_draft(
        call(
            &state,
            Request::SaveDraft {
                draft: make_draft(account_id.clone(), "Retry note", "Queued for retry"),
            },
        )
        .await,
    );
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);
    let (_, _, raw) = imap.drafts().pop().unwrap();

    let message_id = state
        .store
        .get_draft_message_id_header(&saved.id)
        .await
        .unwrap()
        .unwrap();
    let identity = mxr_core::SendIdentity::for_draft(&saved);
    let from =
        crate::handler::mutations::resolve_from_address(&state, &account_id, saved.from.as_ref())
            .await
            .unwrap();
    let command_hash = crate::handler::mutations::send_command_hash(&saved).unwrap();
    let approval = crate::handler::send_recovery::prepare(
        &state,
        &identity,
        &saved,
        &from,
        saved.revision.unwrap(),
        command_hash,
    )
    .await
    .unwrap();
    assert!(state
        .store
        .claim_approved_send(&identity, &approval, &message_id, false)
        .await
        .unwrap());
    let now = chrono::Utc::now();
    let _ = crate::handler::send_recovery::failure(
        &state,
        &identity,
        mxr_core::SendFailure::NotSubmitted {
            phase: mxr_core::SendSubmissionPhase::Dispatch,
            retry_after_secs: Some(60),
            error: mxr_core::MxrError::Provider("temporary timeout".into()),
        },
        false,
        now - chrono::Duration::seconds(600),
    )
    .await;

    imap.apple_mail_send_draft(raw);
    let processed = crate::handler::send_recovery::process_due(&state, now)
        .await
        .unwrap();
    assert_eq!(processed, 0);
    assert!(fake_send.sent_drafts().is_empty());
    let (outcome, _) = state
        .store
        .get_send_outcome(&identity.operation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(outcome.state, mxr_core::SendOutcomeState::NotAccepted);
    assert_eq!(
        outcome
            .recovery
            .as_ref()
            .and_then(|status| status.reason.as_deref()),
        Some("draft_sync_conflict")
    );
    let sync_info = state
        .store
        .get_draft_sync_info(&saved.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sync_info.state, DraftSyncState::Conflicted);
    assert!(sync_info.conflict.as_ref().unwrap().remote_sent);
}

#[tokio::test]
async fn linked_send_fails_closed_when_imap_sent_folder_or_sync_provider_is_unavailable() {
    let account_id = AccountId::new();
    let fake_send = Arc::new(mxr_provider_fake::FakeProvider::new(account_id.clone()));
    let (state, imap, account_id) =
        setup_imap_state_with_account(account_id, Some(fake_send.clone())).await;

    let saved = expect_draft(
        call(
            &state,
            Request::SaveDraft {
                draft: make_draft(account_id.clone(), "No sent folder", "Keep safe"),
            },
        )
        .await,
    );
    assert_eq!(process_pending_draft_sync(&state, false).await.unwrap(), 1);

    imap.remove_sent_mailbox();
    let no_sent_folder_send = call(
        &state,
        Request::SendStoredDraft {
            draft_id: saved.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&saved)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(matches!(no_sent_folder_send, Response::Error { .. }));
    assert!(fake_send.sent_drafts().is_empty());
    assert!(state.store.get_draft(&saved.id).await.unwrap().is_some());

    let send_only_account_id = AccountId::new();
    let send_only_account =
        crate::test_fixtures::test_account_with_id(send_only_account_id.clone());
    let send_only_fake = Arc::new(mxr_provider_fake::FakeProvider::new(
        send_only_account_id.clone(),
    ));
    let send_only_state = Arc::new(
        AppState::in_memory_with_sync_provider(
            send_only_account,
            send_only_fake.clone(),
            Some(send_only_fake.clone()),
        )
        .await
        .unwrap(),
    );
    let pushed = expect_draft(
        call(
            &send_only_state,
            Request::SaveDraftToServer {
                draft: make_draft(
                    send_only_account_id.clone(),
                    "Send-only linked",
                    "Sync provider absent",
                ),
            },
        )
        .await,
    );
    assert!(send_only_state
        .store
        .get_provider_draft_id(&pushed.id)
        .await
        .unwrap()
        .is_some());
    send_only_state.remove_sync_provider_for_test(&send_only_account_id);

    let sync_unavailable_send = call(
        &send_only_state,
        Request::SendStoredDraft {
            draft_id: pushed.id.clone(),
            send_identity: Some(mxr_core::SendIdentity::for_draft(&pushed)),
            override_safety_token: None,
            managed_attachments_reviewed: true,
        },
    )
    .await;
    assert!(matches!(sync_unavailable_send, Response::Error { .. }));
    assert!(send_only_fake.sent_drafts().is_empty());
    assert!(send_only_state
        .store
        .get_draft(&pushed.id)
        .await
        .unwrap()
        .is_some());
}

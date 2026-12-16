#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "IMAP tests unwrap fixture setup for direct failures"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mxr_core::id::AccountId;
use mxr_core::provider::MailSyncProvider;
use mxr_core::types::{FlagUpdate, ImapMailboxCursor, MessageFlags, SyncBatch, SyncCursor};

use crate::config::ImapConfig;
use crate::cursor::ImapCursor;
use crate::generic_backfill::GENERIC_BACKFILL_PAGE_MESSAGES;
use crate::session::{GmailLabelStoreOp, GmailLabelToken, ImapSession, ImapSessionFactory};
use crate::types::{
    FetchedMessage, FolderInfo, ImapCapabilities, MailboxInfo, NamespaceInfo, QresyncInfo,
};
use crate::{ImapProvider, CHANGED_DISCOVERY_WINDOW_MAX, IMAP_FETCH_UID_BATCH_SIZE};

#[derive(Clone)]
struct FakeMailbox {
    uid_validity: u32,
    uid_next: u32,
    omit_uid_next: bool,
    highest_modseq: Option<u64>,
    uids: BTreeSet<u32>,
    modseqs: BTreeMap<u32, u64>,
    flags: BTreeMap<u32, Vec<String>>,
    unparseable: BTreeSet<u32>,
    qresync_vanished: Vec<u32>,
    qresync_changed: Vec<u32>,
}

impl FakeMailbox {
    fn new(uids: impl IntoIterator<Item = u32>, highest_modseq: Option<u64>) -> Self {
        let uids: BTreeSet<u32> = uids.into_iter().collect();
        let uid_next = uids.iter().max().map_or(1, |max| max + 1);
        let initial_modseq = highest_modseq.unwrap_or(1);
        let modseqs = uids.iter().map(|&uid| (uid, initial_modseq)).collect();
        Self {
            uid_validity: 1,
            uid_next,
            omit_uid_next: false,
            highest_modseq,
            uids,
            modseqs,
            flags: BTreeMap::new(),
            unparseable: BTreeSet::new(),
            qresync_vanished: Vec::new(),
            qresync_changed: Vec::new(),
        }
    }

    fn mark_changed(&mut self, uids: impl IntoIterator<Item = u32>, modseq: u64) {
        for uid in uids {
            if self.uids.contains(&uid) {
                self.modseqs.insert(uid, modseq);
            }
        }
        self.highest_modseq = Some(self.highest_modseq.map_or(modseq, |old| old.max(modseq)));
    }

    fn deliver_range(&mut self, start: u32, end: u32, modseq: Option<u64>) {
        for uid in start..=end {
            self.uids.insert(uid);
            if let Some(ms) = modseq {
                self.modseqs.insert(uid, ms);
            }
        }
        self.uid_next = self.uid_next.max(end + 1);
        if let Some(ms) = modseq {
            self.highest_modseq = Some(self.highest_modseq.map_or(ms, |old| old.max(ms)));
        }
    }
}

#[derive(Default)]
struct World {
    capabilities: ImapCapabilities,
    folders: Vec<FolderInfo>,
    mailboxes: HashMap<String, FakeMailbox>,
    fetches: Vec<(String, String, String)>,
    searches: Vec<(String, String)>,
}

type SharedWorld = Arc<Mutex<World>>;

fn parse_uid_set(set: &str, max_uid: u32) -> Vec<(u32, u32)> {
    set.split(',')
        .map(|part| match part.split_once(':') {
            Some((a, b)) => {
                let lo = a.parse::<u32>().unwrap();
                let hi = if b == "*" {
                    max_uid
                } else {
                    b.parse::<u32>().unwrap()
                };
                (lo, hi)
            }
            None => {
                let uid = part.parse::<u32>().unwrap();
                (uid, uid)
            }
        })
        .collect()
}

fn count_uid_set_span(set: &str) -> usize {
    set.split(',')
        .map(|part| match part.split_once(':') {
            Some((a, b)) => {
                let lo = a.parse::<u32>().unwrap();
                let hi = b.parse::<u32>().unwrap();
                (hi.saturating_sub(lo) + 1) as usize
            }
            None => 1,
        })
        .sum()
}

fn extract_changed_since(query: &str) -> Option<u64> {
    let marker = "(CHANGEDSINCE ";
    let start = query.find(marker)? + marker.len();
    let rest = &query[start..];
    let end = rest.find(')')?;
    rest[..end].parse::<u64>().ok()
}

fn fake_message(uid: u32, gmail: bool) -> FetchedMessage {
    let raw = format!(
        "From: sender@example.com\r\nTo: me@test.com\r\nSubject: msg-{uid}\r\nDate: Mon, 1 Jan 2024 12:00:00 +0000\r\nMessage-ID: <msg-{uid}@test.com>\r\nContent-Type: text/plain\r\n\r\nbody-{uid}"
    );
    FetchedMessage {
        uid,
        flags: vec!["\\Seen".to_string()],
        envelope: None,
        body: Some(raw.into_bytes()),
        header: None,
        size: Some(32),
        internal_date: None,
        gmail_labels: if gmail {
            vec!["\\Inbox".to_string()]
        } else {
            vec![]
        },
        gmail_msg_id: None,
        gmail_thread_id: None,
    }
}

fn uid_only_message(uid: u32) -> FetchedMessage {
    FetchedMessage {
        uid,
        flags: vec![],
        envelope: None,
        body: None,
        header: None,
        size: None,
        internal_date: None,
        gmail_labels: vec![],
        gmail_msg_id: None,
        gmail_thread_id: None,
    }
}

struct FakeSession {
    world: SharedWorld,
    selected: Option<String>,
}

#[async_trait]
impl ImapSession for FakeSession {
    async fn capabilities(&mut self) -> crate::session::Result<ImapCapabilities> {
        Ok(self.world.lock().unwrap().capabilities.clone())
    }

    async fn enable(&mut self, _capabilities: &[&str]) -> crate::session::Result<()> {
        Ok(())
    }

    async fn namespace(&mut self) -> crate::session::Result<Option<NamespaceInfo>> {
        Ok(None)
    }

    async fn select(&mut self, mailbox: &str) -> crate::session::Result<MailboxInfo> {
        let w = self.world.lock().unwrap();
        let m = w.mailboxes.get(mailbox).expect("mailbox exists");
        self.selected = Some(mailbox.to_string());
        Ok(MailboxInfo {
            uid_validity: m.uid_validity,
            uid_next: if m.omit_uid_next { 0 } else { m.uid_next },
            exists: u32::try_from(m.uids.len()).unwrap(),
            highest_modseq: m.highest_modseq,
        })
    }

    async fn select_qresync(
        &mut self,
        mailbox: &str,
        _uid_validity: u32,
        _highest_modseq: u64,
        _known_uids: &str,
    ) -> crate::session::Result<QresyncInfo> {
        let info = self.select(mailbox).await?;
        let w = self.world.lock().unwrap();
        let m = w.mailboxes.get(mailbox).expect("mailbox exists");
        Ok(QresyncInfo {
            mailbox: info,
            vanished: m.qresync_vanished.clone(),
            changed: m.qresync_changed.clone(),
        })
    }

    async fn uid_fetch(
        &mut self,
        uid_set: &str,
        query: &str,
    ) -> crate::session::Result<Vec<FetchedMessage>> {
        let mut w = self.world.lock().unwrap();
        let name = self.selected.clone().expect("mailbox selected");
        let gmail = w.capabilities.x_gm_ext_1;
        w.fetches
            .push((name.clone(), uid_set.to_string(), query.to_string()));
        let m = w.mailboxes.get(&name).expect("mailbox exists");
        let max_uid = m.uids.iter().max().copied().unwrap_or(0);
        let since = extract_changed_since(query);
        let uid_only = !query.contains("BODY.PEEK[]");
        let mut out = Vec::new();
        for (lo, hi) in parse_uid_set(uid_set, max_uid) {
            if lo > hi {
                continue;
            }
            for &uid in m.uids.range(lo..=hi) {
                if let Some(since_modseq) = since {
                    let modseq = m.modseqs.get(&uid).copied().unwrap_or(0);
                    if modseq <= since_modseq {
                        continue;
                    }
                }
                if uid_only {
                    let mut msg = uid_only_message(uid);
                    if let Some(flags) = m.flags.get(&uid) {
                        msg.flags = flags.clone();
                    }
                    out.push(msg);
                } else {
                    let mut msg = fake_message(uid, gmail);
                    if m.unparseable.contains(&uid) {
                        msg.body = None;
                    }
                    out.push(msg);
                }
            }
        }
        Ok(out)
    }

    async fn uid_search(&mut self, query: &str) -> crate::session::Result<Vec<u32>> {
        let mut w = self.world.lock().unwrap();
        let name = self.selected.clone().expect("mailbox selected");
        w.searches.push((name.clone(), query.to_string()));
        let m = w.mailboxes.get(&name).expect("mailbox exists");
        match query.strip_prefix("UID ") {
            Some(set) => {
                let max_uid = m.uids.iter().max().copied().unwrap_or(0);
                Ok(parse_uid_set(set, max_uid)
                    .into_iter()
                    .filter(|(lo, hi)| lo <= hi)
                    .flat_map(|(lo, hi)| m.uids.range(lo..=hi).copied())
                    .collect())
            }
            None => Ok(m.uids.iter().copied().collect()),
        }
    }

    async fn uid_store(&mut self, _s: &str, _f: &str) -> crate::session::Result<()> {
        Ok(())
    }

    async fn uid_store_gmail_labels(
        &mut self,
        _s: &str,
        _op: GmailLabelStoreOp,
        _labels: &[GmailLabelToken],
    ) -> crate::session::Result<()> {
        Ok(())
    }

    async fn uid_copy(&mut self, _s: &str, _m: &str) -> crate::session::Result<()> {
        Ok(())
    }

    async fn uid_move(&mut self, _s: &str, _m: &str) -> crate::session::Result<()> {
        Ok(())
    }

    async fn uid_append(
        &mut self,
        _m: &str,
        _f: &[&str],
        _b: &[u8],
    ) -> crate::session::Result<Option<u32>> {
        Ok(None)
    }

    async fn uid_expunge(&mut self, _s: &str) -> crate::session::Result<()> {
        Ok(())
    }

    async fn expunge(&mut self) -> crate::session::Result<()> {
        Ok(())
    }

    async fn list_folders(&mut self) -> crate::session::Result<Vec<FolderInfo>> {
        Ok(self.world.lock().unwrap().folders.clone())
    }

    async fn create_mailbox(&mut self, _m: &str) -> crate::session::Result<()> {
        Ok(())
    }

    async fn rename_mailbox(&mut self, _o: &str, _n: &str) -> crate::session::Result<()> {
        Ok(())
    }

    async fn delete_mailbox(&mut self, _m: &str) -> crate::session::Result<()> {
        Ok(())
    }

    async fn logout(&mut self) -> crate::session::Result<()> {
        Ok(())
    }
}

struct FakeFactory {
    world: SharedWorld,
}

#[async_trait]
impl ImapSessionFactory for FakeFactory {
    async fn create_session(&self) -> crate::session::Result<Box<dyn ImapSession>> {
        Ok(Box::new(FakeSession {
            world: self.world.clone(),
            selected: None,
        }))
    }
}

fn folder_info(name: &str, special_use: Option<&str>) -> FolderInfo {
    FolderInfo {
        name: name.to_string(),
        special_use: special_use.map(str::to_string),
        ..Default::default()
    }
}

fn provider_for(world: &SharedWorld) -> ImapProvider {
    let config = ImapConfig::new(
        "imap.test.com".to_string(),
        993,
        "me@test.com".to_string(),
        "test/imap".to_string(),
        true,
        true,
    );
    ImapProvider::with_session_factory(
        AccountId::new(),
        config,
        Box::new(FakeFactory {
            world: world.clone(),
        }),
    )
}

fn assert_all_body_fetches_bounded(world: &SharedWorld) {
    let fetches = world.lock().unwrap().fetches.clone();
    for (mailbox, uid_set, query) in fetches {
        assert!(
            !uid_set.contains('*'),
            "unbounded UID FETCH `{uid_set}` on {mailbox} with query `{query}`"
        );
        if query.contains("BODY.PEEK[]") {
            let count = count_uid_set_span(&uid_set);
            assert!(
                count <= IMAP_FETCH_UID_BATCH_SIZE,
                "body UID FETCH `{uid_set}` on {mailbox} exceeded chunk cap ({count} > {IMAP_FETCH_UID_BATCH_SIZE})"
            );
        }
    }
}

fn mailbox_cursor(cursor: &SyncCursor, name: &str) -> ImapMailboxCursor {
    ImapCursor::decode(cursor)
        .unwrap()
        .unwrap()
        .into_mailboxes()
        .into_iter()
        .find(|m| m.mailbox == name)
        .expect("mailbox cursor present")
}

async fn drain_pages(
    provider: &ImapProvider,
    mut cursor: SyncCursor,
) -> (Vec<SyncBatch>, SyncCursor) {
    let mut batches = Vec::new();
    let mut terminated = false;
    for _ in 0..32 {
        let batch = provider.sync_messages(&cursor).await.unwrap();
        assert!(batch.upserted.len() <= GENERIC_BACKFILL_PAGE_MESSAGES);
        cursor = batch.next_cursor.clone();
        let has_more = batch.has_more;
        batches.push(batch);
        if !has_more {
            terminated = true;
            break;
        }
    }
    assert!(
        terminated,
        "delta pagination did not terminate within 32 pages"
    );
    (batches, cursor)
}

#[tokio::test]
async fn newly_discovered_folder_hands_off_to_paged_backfill_without_unbounded_fetch() {
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities::default(),
        folders: vec![
            folder_info("INBOX", Some("\\Inbox")),
            folder_info("Archive", Some("\\Archive")),
            folder_info("Empty", None),
        ],
        mailboxes: HashMap::from([
            ("INBOX".to_string(), FakeMailbox::new(1..=5, None)),
            ("Archive".to_string(), FakeMailbox::new(1..=750, None)),
            ("Empty".to_string(), FakeMailbox::new([], None)),
        ]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 5,
            highest_modseq: None,
        }],
        None,
    )
    .encode();

    let handoff = provider.sync_messages(&cursor).await.unwrap();
    assert_eq!(handoff.upserted.len(), 1);
    assert_eq!(handoff.upserted[0].envelope.provider_id, "INBOX:5");
    assert!(handoff.has_more);
    assert!(provider.is_backfill_cursor(&handoff.next_cursor));
    assert!(
        !world
            .lock()
            .unwrap()
            .fetches
            .iter()
            .any(|(m, _, _)| m == "Archive"),
        "Archive must not fetch bodies during delta handoff"
    );

    let state = ImapCursor::decode(&handoff.next_cursor)
        .unwrap()
        .unwrap()
        .into_generic_backfill()
        .expect("backfill cursor");
    let completed_names: Vec<_> = state.completed.iter().map(|m| m.mailbox.as_str()).collect();
    assert_eq!(completed_names, vec!["INBOX", "Empty"]);
    let pending_names: Vec<_> = state.pending.iter().map(|f| f.mailbox.as_str()).collect();
    assert_eq!(pending_names, vec!["Archive"]);

    let (pages, final_cursor) = drain_pages(&provider, handoff.next_cursor).await;
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].upserted.len(), 500);
    assert_eq!(pages[1].upserted.len(), 250);
    assert_eq!(mailbox_cursor(&final_cursor, "INBOX").uid_next, 6);
    assert_eq!(mailbox_cursor(&final_cursor, "Archive").uid_next, 751);
    assert_all_body_fetches_bounded(&world);
}

#[tokio::test]
async fn condstore_changed_since_paginates_bulk_changes_and_holds_modseq_until_done() {
    let mut inbox = FakeMailbox::new(1..=1200, Some(10));
    inbox.mark_changed(1..=1150, 40);
    inbox.unparseable.insert(10);
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities {
            condstore: true,
            ..Default::default()
        },
        folders: vec![folder_info("INBOX", Some("\\Inbox"))],
        mailboxes: HashMap::from([("INBOX".to_string(), inbox)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 1201,
            highest_modseq: Some(10),
        }],
        None,
    )
    .encode();

    let first = provider.sync_messages(&cursor).await.unwrap();
    assert!(first.has_more);
    assert_eq!(first.upserted.len(), 499);
    assert_eq!(
        mailbox_cursor(&first.next_cursor, "INBOX").highest_modseq,
        Some(10)
    );
    assert_eq!(mailbox_cursor(&first.next_cursor, "INBOX").uid_next, 1201);

    let second = provider.sync_messages(&first.next_cursor).await.unwrap();
    assert!(second.has_more);
    assert_eq!(second.upserted.len(), 500);
    assert_eq!(
        mailbox_cursor(&second.next_cursor, "INBOX").highest_modseq,
        Some(10)
    );

    let third = provider.sync_messages(&second.next_cursor).await.unwrap();
    assert!(!third.has_more);
    assert_eq!(third.upserted.len(), 150);
    assert_eq!(
        mailbox_cursor(&third.next_cursor, "INBOX").highest_modseq,
        Some(40)
    );
    assert_eq!(mailbox_cursor(&third.next_cursor, "INBOX").uid_next, 1201);

    let decoded = ImapCursor::decode(&third.next_cursor).unwrap().unwrap();
    assert_eq!(decoded.folder_delta()["INBOX"].retry_uids, vec![10]);

    assert!(
        !world
            .lock()
            .unwrap()
            .fetches
            .iter()
            .any(|(_, _, q)| q.contains("BODY.PEEK[]") && q.contains("CHANGEDSINCE")),
        "CONDSTORE must never fetch full bodies with CHANGEDSINCE directly"
    );
    assert_all_body_fetches_bounded(&world);

    world
        .lock()
        .unwrap()
        .mailboxes
        .get_mut("INBOX")
        .unwrap()
        .unparseable
        .clear();
    let retry = provider.sync_messages(&third.next_cursor).await.unwrap();
    assert!(!retry.has_more);
    assert_eq!(retry.upserted.len(), 1);
    assert_eq!(retry.upserted[0].envelope.provider_id, "INBOX:10");
    assert_eq!(
        ImapCursor::decode(&retry.next_cursor)
            .unwrap()
            .unwrap()
            .folder_delta()
            .len(),
        0
    );
}

#[tokio::test]
async fn large_new_mail_burst_in_generic_folder_paginates_without_premature_modseq() {
    let mut inbox = FakeMailbox::new(1..=99, Some(50));
    inbox.mark_changed([20], 60);
    inbox.deliver_range(100, 1299, Some(900));
    inbox.unparseable.insert(150);
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities {
            condstore: true,
            ..Default::default()
        },
        folders: vec![folder_info("INBOX", Some("\\Inbox"))],
        mailboxes: HashMap::from([("INBOX".to_string(), inbox)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 100,
            highest_modseq: Some(50),
        }],
        None,
    )
    .encode();

    let first = provider.sync_messages(&cursor).await.unwrap();
    assert!(first.has_more);
    assert_eq!(first.upserted.len(), 499);
    let first_mailbox = mailbox_cursor(&first.next_cursor, "INBOX");
    assert_eq!(first_mailbox.uid_next, 599);
    assert_eq!(first_mailbox.highest_modseq, Some(50));

    world
        .lock()
        .unwrap()
        .mailboxes
        .get_mut("INBOX")
        .unwrap()
        .mark_changed([50], 905);

    let second = provider.sync_messages(&first.next_cursor).await.unwrap();
    assert!(second.has_more);
    assert_eq!(second.upserted.len(), 500);
    let second_mailbox = mailbox_cursor(&second.next_cursor, "INBOX");
    assert_eq!(second_mailbox.uid_next, 1099);
    assert_eq!(second_mailbox.highest_modseq, Some(50));

    let third = provider.sync_messages(&second.next_cursor).await.unwrap();
    assert!(third.has_more);
    assert_eq!(third.upserted.len(), 201);
    let third_mailbox = mailbox_cursor(&third.next_cursor, "INBOX");
    assert_eq!(third_mailbox.uid_next, 1300);
    assert_eq!(third_mailbox.highest_modseq, Some(900));

    world
        .lock()
        .unwrap()
        .mailboxes
        .get_mut("INBOX")
        .unwrap()
        .unparseable
        .clear();

    let fourth = provider.sync_messages(&third.next_cursor).await.unwrap();
    assert!(!fourth.has_more);
    let fourth_ids: BTreeSet<String> = fourth
        .upserted
        .iter()
        .map(|m| m.envelope.provider_id.clone())
        .collect();
    assert_eq!(
        fourth_ids,
        BTreeSet::from(["INBOX:50".to_string(), "INBOX:150".to_string()])
    );
    assert_eq!(
        mailbox_cursor(&fourth.next_cursor, "INBOX").highest_modseq,
        Some(905)
    );

    let mut seen = BTreeSet::new();
    for batch in [&first, &second, &third, &fourth] {
        for msg in &batch.upserted {
            assert!(
                seen.insert(msg.envelope.provider_id.clone()),
                "duplicate provider_id {}",
                msg.envelope.provider_id
            );
        }
    }
    assert_eq!(seen.len(), 1202);
    assert_all_body_fetches_bounded(&world);
}

#[tokio::test]
async fn large_new_mail_burst_in_gmail_all_mail_paginates_without_premature_modseq() {
    let mut all_mail = FakeMailbox::new(1..=99, Some(50));
    all_mail.mark_changed([10, 20], 60);
    all_mail.deliver_range(100, 1299, Some(900));
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities {
            x_gm_ext_1: true,
            condstore: true,
            ..Default::default()
        },
        folders: vec![
            folder_info("INBOX", Some("\\Inbox")),
            folder_info("All Mail", Some("\\All")),
        ],
        mailboxes: HashMap::from([("All Mail".to_string(), all_mail)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "All Mail".to_string(),
            uid_validity: 1,
            uid_next: 100,
            highest_modseq: Some(50),
        }],
        None,
    )
    .encode();

    let first = provider.sync_messages(&cursor).await.unwrap();
    assert!(first.has_more);
    assert_eq!(first.upserted.len(), 500);
    let first_mailbox = mailbox_cursor(&first.next_cursor, "All Mail");
    assert_eq!(first_mailbox.uid_next, 598);
    assert_eq!(first_mailbox.highest_modseq, Some(50));

    world
        .lock()
        .unwrap()
        .mailboxes
        .get_mut("All Mail")
        .unwrap()
        .mark_changed([30], 905);

    let second = provider.sync_messages(&first.next_cursor).await.unwrap();
    assert!(second.has_more);
    assert_eq!(second.upserted.len(), 500);
    let second_mailbox = mailbox_cursor(&second.next_cursor, "All Mail");
    assert_eq!(second_mailbox.uid_next, 1098);
    assert_eq!(second_mailbox.highest_modseq, Some(50));

    let third = provider.sync_messages(&second.next_cursor).await.unwrap();
    assert!(third.has_more);
    assert_eq!(third.upserted.len(), 202);
    let third_mailbox = mailbox_cursor(&third.next_cursor, "All Mail");
    assert_eq!(third_mailbox.uid_next, 1300);
    assert_eq!(third_mailbox.highest_modseq, Some(900));

    let fourth = provider.sync_messages(&third.next_cursor).await.unwrap();
    assert!(!fourth.has_more);
    assert_eq!(fourth.upserted.len(), 1);
    assert_eq!(fourth.upserted[0].envelope.provider_id, "All Mail:30");
    assert_eq!(
        mailbox_cursor(&fourth.next_cursor, "All Mail").highest_modseq,
        Some(905)
    );
    assert_all_body_fetches_bounded(&world);
}

#[tokio::test]
async fn missing_uid_next_zero_fallback_paginates_and_preserves_progress() {
    let mut inbox = FakeMailbox::new(1..=1150, None);
    inbox.omit_uid_next = true;
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities::default(),
        folders: vec![folder_info("INBOX", Some("\\Inbox"))],
        mailboxes: HashMap::from([("INBOX".to_string(), inbox)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let legacy_zero_cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 0,
            highest_modseq: None,
        }],
        None,
    )
    .encode();

    let (pages, synced_cursor) = drain_pages(&provider, legacy_zero_cursor).await;
    assert_eq!(pages.len(), 3);
    assert_eq!(pages[0].upserted.len(), 500);
    assert_eq!(pages[1].upserted.len(), 500);
    assert_eq!(pages[2].upserted.len(), 150);
    assert_eq!(mailbox_cursor(&synced_cursor, "INBOX").uid_next, 1151);
    assert_all_body_fetches_bounded(&world);

    let body_fetch_count = || {
        world
            .lock()
            .unwrap()
            .fetches
            .iter()
            .filter(|(_, _, query)| query.contains("BODY.PEEK[]"))
            .count()
    };
    let fetch_count_before_steady = body_fetch_count();
    let steady = provider.sync_messages(&synced_cursor).await.unwrap();
    assert!(!steady.has_more);
    assert_eq!(steady.upserted.len(), 0);
    assert_eq!(mailbox_cursor(&steady.next_cursor, "INBOX").uid_next, 1151);
    assert_eq!(body_fetch_count(), fetch_count_before_steady);

    world
        .lock()
        .unwrap()
        .mailboxes
        .get_mut("INBOX")
        .unwrap()
        .uids
        .clear();
    let emptied = provider.sync_messages(&steady.next_cursor).await.unwrap();
    assert!(!emptied.has_more);
    assert_eq!(mailbox_cursor(&emptied.next_cursor, "INBOX").uid_next, 1151);
}

#[tokio::test]
async fn qresync_large_changed_set_paginates_in_bounded_chunks() {
    let mut inbox = FakeMailbox::new(1..=1200, Some(10));
    inbox.uids.remove(&2);
    inbox.mark_changed(10..=1109, 40);
    inbox.qresync_vanished = vec![2];
    inbox.qresync_changed = (10..=1109).collect();
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities {
            condstore: true,
            qresync: true,
            ..Default::default()
        },
        folders: vec![folder_info("INBOX", Some("\\Inbox"))],
        mailboxes: HashMap::from([("INBOX".to_string(), inbox)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 1201,
            highest_modseq: Some(10),
        }],
        None,
    )
    .encode();

    let first = provider.sync_messages(&cursor).await.unwrap();
    assert!(first.has_more);
    assert_eq!(first.deleted_provider_ids, vec!["INBOX:2"]);
    assert_eq!(first.upserted.len(), 500);
    assert_eq!(
        mailbox_cursor(&first.next_cursor, "INBOX").highest_modseq,
        Some(10)
    );

    let (rest, final_cursor) = drain_pages(&provider, first.next_cursor).await;
    assert_eq!(rest.len(), 2);
    assert_eq!(rest[0].upserted.len(), 500);
    assert_eq!(rest[1].upserted.len(), 100);
    assert_eq!(
        mailbox_cursor(&final_cursor, "INBOX").highest_modseq,
        Some(40)
    );
    assert_all_body_fetches_bounded(&world);
}

#[tokio::test]
async fn multi_folder_burst_respects_shared_batch_cap_and_preserves_delta_across_backfill() {
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities::default(),
        folders: vec![
            folder_info("INBOX", Some("\\Inbox")),
            folder_info("Work", None),
            folder_info("Archive", Some("\\Archive")),
        ],
        mailboxes: HashMap::from([
            ("INBOX".to_string(), FakeMailbox::new(1..=700, None)),
            ("Work".to_string(), FakeMailbox::new(1..=700, None)),
            ("Archive".to_string(), FakeMailbox::new(1..=200, None)),
        ]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![
            ImapMailboxCursor {
                mailbox: "INBOX".to_string(),
                uid_validity: 1,
                uid_next: 1,
                highest_modseq: None,
            },
            ImapMailboxCursor {
                mailbox: "Work".to_string(),
                uid_validity: 1,
                uid_next: 1,
                highest_modseq: None,
            },
        ],
        None,
    )
    .encode();

    let (pages, final_cursor) = drain_pages(&provider, cursor).await;
    let total_upserted: usize = pages.iter().map(|b| b.upserted.len()).sum();
    assert_eq!(total_upserted, 1600);
    assert_eq!(mailbox_cursor(&final_cursor, "INBOX").uid_next, 701);
    assert_eq!(mailbox_cursor(&final_cursor, "Work").uid_next, 701);
    assert_eq!(mailbox_cursor(&final_cursor, "Archive").uid_next, 201);
    assert_all_body_fetches_bounded(&world);
}

#[tokio::test]
async fn wide_uid_spans_window_discovery_for_gmail_changes_and_new_mail_bursts() {
    let mut all_mail = FakeMailbox::new((1..=600).chain(80_001..=80_050), Some(10));
    all_mail.uid_next = 100_000;
    all_mail.mark_changed((1..=600).chain(80_001..=80_050), 20);
    all_mail.deliver_range(100_000, 100_599, Some(30));
    all_mail.deliver_range(190_000, 190_049, Some(30));
    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities {
            x_gm_ext_1: true,
            condstore: true,
            ..Default::default()
        },
        folders: vec![
            folder_info("INBOX", Some("\\Inbox")),
            folder_info("All Mail", Some("\\All")),
        ],
        mailboxes: HashMap::from([("All Mail".to_string(), all_mail)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "All Mail".to_string(),
            uid_validity: 1,
            uid_next: 100_000,
            highest_modseq: Some(10),
        }],
        None,
    )
    .encode();

    let (pages, final_cursor) = drain_pages(&provider, cursor).await;
    let total_upserted: usize = pages.iter().map(|b| b.upserted.len()).sum();
    assert_eq!(total_upserted, 1300);
    let final_mailbox = mailbox_cursor(&final_cursor, "All Mail");
    assert_eq!(final_mailbox.uid_next, 190_050);
    assert_eq!(final_mailbox.highest_modseq, Some(30));

    assert_all_body_fetches_bounded(&world);
    let max_window = CHANGED_DISCOVERY_WINDOW_MAX as usize;
    for (mailbox, uid_set, query) in &world.lock().unwrap().fetches {
        if query.contains("CHANGEDSINCE") {
            let span = count_uid_set_span(uid_set);
            assert!(
                span <= max_window,
                "CHANGEDSINCE discovery `{uid_set}` on {mailbox} exceeded window cap ({span} > {max_window})"
            );
        }
    }
    for (mailbox, query) in &world.lock().unwrap().searches {
        if let Some(uid_set) = query.strip_prefix("UID ") {
            let span = count_uid_set_span(uid_set);
            assert!(
                span <= max_window,
                "UID SEARCH `{query}` on {mailbox} exceeded window cap ({span} > {max_window})"
            );
        }
    }
}

#[tokio::test]
async fn condstore_nomodseq_refreshes_seen_flags_on_existing_uids() {
    let mut inbox = FakeMailbox::new(1..=3, None);
    inbox.flags.insert(1, vec!["\\Seen".to_string()]);
    inbox.flags.insert(
        2,
        vec![
            "\\Seen".to_string(),
            "\\Flagged".to_string(),
            "$Important".to_string(),
        ],
    );
    inbox.flags.insert(3, vec![]);

    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities {
            condstore: true,
            ..Default::default()
        },
        folders: vec![folder_info("INBOX", Some("\\Inbox"))],
        mailboxes: HashMap::from([("INBOX".to_string(), inbox)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 4,
            highest_modseq: None,
        }],
        None,
    )
    .encode();

    let batch = provider.sync_messages(&cursor).await.unwrap();
    assert!(!batch.has_more);
    assert!(batch.upserted.is_empty());
    assert_eq!(
        batch.flag_updates,
        vec![
            FlagUpdate {
                provider_message_id: "INBOX:1".to_string(),
                flags: MessageFlags::READ,
                keywords: vec![],
            },
            FlagUpdate {
                provider_message_id: "INBOX:2".to_string(),
                flags: MessageFlags::READ | MessageFlags::STARRED,
                keywords: vec!["$Important".to_string()],
            },
            FlagUpdate {
                provider_message_id: "INBOX:3".to_string(),
                flags: MessageFlags::empty(),
                keywords: vec![],
            },
        ]
    );
    let fetches = world.lock().unwrap().fetches.clone();
    assert!(
        fetches
            .iter()
            .any(|(mb, set, query)| mb == "INBOX" && set == "1:3" && query == "(UID FLAGS)"),
        "expected lightweight (UID FLAGS) fetch; got {fetches:?}"
    );
    assert!(
        fetches
            .iter()
            .all(|(_, _, query)| !query.contains("BODY.PEEK[]")),
        "NOMODSEQ flag refresh must not re-fetch bodies; got {fetches:?}"
    );
}

#[tokio::test]
async fn non_condstore_flag_refresh_pages_without_blocking_new_mail() {
    let mut inbox = FakeMailbox::new(1..=651, None);
    inbox.flags.insert(1, vec!["\\Seen".to_string()]);
    inbox.flags.insert(600, vec!["\\Flagged".to_string()]);

    let world = Arc::new(Mutex::new(World {
        capabilities: ImapCapabilities::default(),
        folders: vec![folder_info("INBOX", Some("\\Inbox"))],
        mailboxes: HashMap::from([("INBOX".to_string(), inbox)]),
        ..Default::default()
    }));
    let provider = provider_for(&world);
    let cursor = ImapCursor::new(
        vec![ImapMailboxCursor {
            mailbox: "INBOX".to_string(),
            uid_validity: 1,
            uid_next: 651,
            highest_modseq: None,
        }],
        None,
    )
    .encode();

    let first = provider.sync_messages(&cursor).await.unwrap();
    assert!(!first.has_more);
    assert_eq!(first.upserted.len(), 1);
    assert_eq!(first.upserted[0].envelope.provider_id, "INBOX:651");
    assert_eq!(first.flag_updates.len(), 500);
    assert!(first
        .flag_updates
        .iter()
        .any(|u| u.provider_message_id == "INBOX:1" && u.flags.contains(MessageFlags::READ)));

    let second = provider.sync_messages(&first.next_cursor).await.unwrap();
    assert!(!second.has_more);
    assert!(second.upserted.is_empty());
    assert_eq!(second.flag_updates.len(), 151);
    assert!(second
        .flag_updates
        .iter()
        .any(|u| u.provider_message_id == "INBOX:600" && u.flags.contains(MessageFlags::STARRED)));
}

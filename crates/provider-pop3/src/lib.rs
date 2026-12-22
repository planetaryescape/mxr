//! RFC 1939 + RFC 2449 + RFC 2595 POP3 sync adapter for mxr.

pub mod client;
pub mod config;
pub mod cursor;
pub mod error;
pub mod parse;

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use mxr_core::error::MxrError;
use mxr_core::id::{AccountId, LabelId};
use mxr_core::provider::MailSyncProvider;
use mxr_core::types::{
    system_labels, Label, LabelKind, MutateCaps, Mutation, PushCaps, Role, SearchCaps, SyncBatch,
    SyncCapabilities, SyncCaps, SyncCursor, SyncedMessage,
};
use mxr_mail_parse::recent_message::RecentMessage;

pub use client::{probe_server_certificate_sha256, test_connection, Pop3Client};
pub use config::{is_loopback_host, Pop3Config, Pop3TlsMode};
pub use cursor::Pop3Cursor;
pub use error::Pop3Error;

/// Maximum number of unseen POP3 messages fetched in a single `sync_messages` batch.
pub const POP3_SYNC_PAGE_SIZE: usize = 100;

/// Decides which fetched messages must stay on the server for now.
#[async_trait]
pub trait DeleteHold: fmt::Debug + Send + Sync {
    /// Return the UIDLs that must not be deleted yet.
    async fn held(&self, uidls: &BTreeSet<String>) -> Result<BTreeSet<String>, MxrError>;
}

/// POP3 implementation of [`MailSyncProvider`].
#[derive(Debug, Clone)]
pub struct Pop3Provider {
    account_id: AccountId,
    config: Pop3Config,
    recent_message: RecentMessage,
    delete_hold: Option<Arc<dyn DeleteHold>>,
}

impl Pop3Provider {
    /// Construct a new POP3 provider for an account.
    pub fn new(account_id: AccountId, config: Pop3Config) -> Self {
        Self {
            account_id,
            config,
            recent_message: RecentMessage::default(),
            delete_hold: None,
        }
    }

    /// With `leave_on_server = false`, keep a message that has attachments on
    /// the server until `hold` releases it.
    #[must_use]
    pub fn with_delete_hold(mut self, hold: Arc<dyn DeleteHold>) -> Self {
        self.delete_hold = Some(hold);
        self
    }

    /// Borrow the provider's connection configuration.
    pub const fn config(&self) -> &Pop3Config {
        &self.config
    }

    /// Connect, authenticate, issue `STAT`, and `QUIT`.
    pub async fn test_connection(&self) -> Result<(), Pop3Error> {
        client::test_connection(&self.config).await
    }

    async fn connect_authenticated(&self) -> Result<Pop3Client, MxrError> {
        let mut client = Pop3Client::connect(&self.config)
            .await
            .map_err(MxrError::from)?;
        client
            .authenticate(
                &self.config.username,
                &self.config.password,
                self.config.auth_required,
            )
            .await
            .map_err(MxrError::from)?;
        Ok(client)
    }

    async fn download_message(&self, provider_message_id: &str) -> Result<Vec<u8>, MxrError> {
        let mut client = self.connect_authenticated().await?;
        let entries = client.uidl().await.map_err(MxrError::from)?;
        let target = entries
            .into_iter()
            .find(|(_, uidl)| uidl == provider_message_id)
            .map(|(msg_num, _)| msg_num);

        let Some(msg_num) = target else {
            let _ = client.quit().await;
            return Err(MxrError::NotFound(format!(
                "POP3 message not found: {provider_message_id}"
            )));
        };

        let raw = client.retr(msg_num).await.map_err(MxrError::from)?;
        let _ = client.quit().await;
        Ok(raw)
    }
}

#[async_trait]
impl MailSyncProvider for Pop3Provider {
    fn name(&self) -> &str {
        "pop3"
    }

    fn account_id(&self) -> &AccountId {
        &self.account_id
    }

    fn capabilities(&self) -> SyncCapabilities {
        SyncCapabilities {
            sync: SyncCaps {
                delta: true,
                native_threading: false,
            },
            mutate: MutateCaps {
                labels: false,
                batch_operations: false,
                custom_keywords: false,
            },
            search: SearchCaps { server_side: false },
            push: PushCaps { streaming: false },
        }
    }

    fn exclusive_session(&self) -> bool {
        true
    }

    fn describe_cursor(&self, cursor: &SyncCursor) -> String {
        if cursor.is_empty() {
            return "initial".to_string();
        }
        match Pop3Cursor::decode(cursor) {
            Ok(decoded) => decoded.describe(),
            Err(_) => format!("expired len={}", cursor.as_bytes().len()),
        }
    }

    async fn server_certificate_sha256(&self) -> mxr_core::provider::Result<Option<String>> {
        client::probe_server_certificate_sha256(&self.config)
            .await
            .map_err(MxrError::from)
    }

    async fn authenticate(&mut self) -> mxr_core::provider::Result<()> {
        client::test_connection(&self.config)
            .await
            .map_err(MxrError::from)
    }

    async fn refresh_auth(&mut self) -> mxr_core::provider::Result<()> {
        Ok(())
    }

    async fn sync_labels(&self) -> mxr_core::provider::Result<Vec<Label>> {
        Ok(vec![Label {
            id: LabelId::from_scoped_provider_id(&self.account_id, "pop3", system_labels::INBOX),
            account_id: self.account_id.clone(),
            name: system_labels::INBOX.to_string(),
            kind: LabelKind::System,
            color: None,
            provider_id: system_labels::INBOX.to_string(),
            unread_count: 0,
            total_count: 0,
            role: Some(Role::Inbox),
        }])
    }

    async fn sync_messages(&self, cursor: &SyncCursor) -> mxr_core::provider::Result<SyncBatch> {
        let decoded = Pop3Cursor::decode(cursor)?;
        let mut next_seen_uidls = decoded.seen_uidls().clone();

        let mut client = self.connect_authenticated().await?;
        let entries = client.uidl().await.map_err(MxrError::from)?;

        let current_uidls: BTreeSet<String> =
            entries.iter().map(|(_, uidl)| uidl.clone()).collect();

        let mut seen_in_listing = BTreeSet::new();
        let unseen: Vec<(u32, String)> = entries
            .iter()
            .filter(|(_, uidl)| {
                !decoded.seen_uidls().contains(uidl) && seen_in_listing.insert(uidl.clone())
            })
            .cloned()
            .collect();

        let total_unseen = unseen.len();
        let page_len = total_unseen.min(POP3_SYNC_PAGE_SIZE);
        let remaining_unseen = total_unseen.saturating_sub(page_len);

        let mut upserted = Vec::with_capacity(page_len);
        let mut delete_now = BTreeSet::new();
        let mut delete_later = BTreeSet::new();

        for (msg_num, uidl) in unseen.iter().take(page_len) {
            let raw = client.retr(*msg_num).await.map_err(MxrError::from)?;
            match parse::parse_pop3_message(&raw, uidl, &self.account_id) {
                Ok(synced) => {
                    if self.delete_hold.is_some() && !synced.body.attachments.is_empty() {
                        delete_later.insert(uidl.clone());
                    } else {
                        delete_now.insert(uidl.clone());
                    }
                    upserted.push(synced);
                    next_seen_uidls.insert(uidl.clone());
                }
                Err(err) => {
                    tracing::warn!(
                        uidl = %uidl,
                        msg_num = *msg_num,
                        error = %err,
                        "skipping POP3 message that failed to parse"
                    );
                }
            }
        }

        let mut deleted_provider_ids = Vec::new();
        if !self.config.leave_on_server {
            let waiting: BTreeSet<String> = decoded
                .pending_delete()
                .intersection(&current_uidls)
                .cloned()
                .collect();
            let held = match &self.delete_hold {
                Some(hold) if !waiting.is_empty() => hold.held(&waiting).await?,
                _ => BTreeSet::new(),
            };
            delete_now.extend(waiting.difference(&held).cloned());
            delete_later.extend(waiting.intersection(&held).cloned());
            for (msg_num, uidl) in &entries {
                if delete_now.remove(uidl) {
                    client.dele(*msg_num).await.map_err(MxrError::from)?;
                }
            }
            client.quit().await.map_err(MxrError::from)?;
            for seen in decoded.seen_uidls() {
                if !current_uidls.contains(seen) {
                    next_seen_uidls.remove(seen);
                }
            }
        } else {
            delete_later.clear();
            for seen in decoded.seen_uidls() {
                if !current_uidls.contains(seen) {
                    deleted_provider_ids.push(seen.clone());
                    next_seen_uidls.remove(seen);
                }
            }
            let _ = client.quit().await;
        }

        Ok(SyncBatch {
            upserted,
            deleted_provider_ids,
            label_changes: Vec::new(),
            flag_updates: Vec::new(),
            next_cursor: Pop3Cursor::new(next_seen_uidls)
                .with_pending_delete(delete_later)
                .encode(),
            has_more: remaining_unseen > 0,
            threads_changed: Vec::new(),
            remaining_estimate: (total_unseen > 0)
                .then(|| u32::try_from(total_unseen).unwrap_or(u32::MAX)),
        })
    }

    async fn fetch_message(
        &self,
        provider_message_id: &str,
    ) -> mxr_core::provider::Result<Option<SyncedMessage>> {
        let mut client = self.connect_authenticated().await?;
        let entries = client.uidl().await.map_err(MxrError::from)?;
        let target = entries
            .into_iter()
            .find(|(_, uidl)| uidl == provider_message_id)
            .map(|(msg_num, _)| msg_num);

        let Some(msg_num) = target else {
            let _ = client.quit().await;
            return Ok(None);
        };

        let raw = client.retr(msg_num).await.map_err(MxrError::from)?;
        let _ = client.quit().await;

        parse::parse_pop3_message(&raw, provider_message_id, &self.account_id)
            .map(Some)
            .map_err(MxrError::from)
    }

    async fn fetch_attachment(
        &self,
        provider_message_id: &str,
        provider_attachment_id: &str,
    ) -> mxr_core::provider::Result<Vec<u8>> {
        let raw = self
            .recent_message
            .get_or_fetch(
                provider_message_id,
                self.download_message(provider_message_id),
            )
            .await?;

        parse::extract_attachment_bytes(&raw, provider_attachment_id)
    }

    async fn apply_mutation(
        &self,
        _mutation_id: &str,
        mutation: &Mutation,
    ) -> mxr_core::provider::Result<()> {
        match mutation {
            Mutation::Trash {
                provider_message_id,
            } => {
                let mut client = self.connect_authenticated().await?;
                let entries = client.uidl().await.map_err(MxrError::from)?;
                let target = entries
                    .into_iter()
                    .find(|(_, uidl)| uidl == provider_message_id)
                    .map(|(msg_num, _)| msg_num);

                let Some(msg_num) = target else {
                    let _ = client.quit().await;
                    return Err(MxrError::NotFound(format!(
                        "POP3 message not found: {provider_message_id}"
                    )));
                };

                client.dele(msg_num).await.map_err(MxrError::from)?;
                client.quit().await.map_err(MxrError::from)?;
                Ok(())
            }
            Mutation::SetRead { .. } | Mutation::SetStarred { .. } => Ok(()),
            Mutation::ModifyLabels { .. } => Err(MxrError::Unsupported(
                "POP3 does not support server-side labels or folders".to_string(),
            )),
            Mutation::SetKeywords { .. } => Err(MxrError::Unsupported(
                "POP3 does not support custom keywords".to_string(),
            )),
        }
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests unwrap fixture setup")]
mod tests {
    use std::sync::Mutex;

    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    use super::*;

    struct MockPop3State {
        username: String,
        password: String,
        messages: Vec<(String, Vec<u8>)>,
        commands: Vec<String>,
    }

    fn dot_stuff_bytes(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(raw.len() + 16);
        let mut start = 0;
        while start < raw.len() {
            let end = raw[start..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(raw.len(), |pos| start + pos + 1);
            let line = &raw[start..end];
            if line.starts_with(b".") {
                out.push(b'.');
            }
            out.extend_from_slice(line);
            start = end;
        }
        if !out.ends_with(b"\r\n") {
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b".\r\n");
        out
    }

    async fn spawn_mock_pop3_server(
        state: Arc<Mutex<MockPop3State>>,
    ) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let state = Arc::clone(&state);
                tokio::spawn(async move {
                    let mut reader = BufReader::new(socket);
                    if reader
                        .get_mut()
                        .write_all(b"+OK mock POP3 server ready\r\n")
                        .await
                        .is_err()
                    {
                        return;
                    }
                    let mut authed = false;
                    let mut pending_user: Option<String> = None;
                    let mut pending_deletes: BTreeSet<usize> = BTreeSet::new();
                    let mut line = String::new();

                    loop {
                        line.clear();
                        let Ok(n) = reader.read_line(&mut line).await else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        let trimmed = line.trim_end_matches(['\r', '\n']);
                        {
                            let mut guard = state.lock().unwrap();
                            guard.commands.push(trimmed.to_string());
                        }
                        let (verb, arg) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
                        let upper = verb.to_ascii_uppercase();

                        match upper.as_str() {
                            "USER" => {
                                pending_user = Some(arg.to_string());
                                let _ = reader.get_mut().write_all(b"+OK user accepted\r\n").await;
                            }
                            "PASS" => {
                                let ok = {
                                    let guard = state.lock().unwrap();
                                    pending_user.as_deref() == Some(guard.username.as_str())
                                        && arg == guard.password
                                };
                                if ok {
                                    authed = true;
                                    let _ = reader.get_mut().write_all(b"+OK logged in\r\n").await;
                                } else {
                                    let _ = reader
                                        .get_mut()
                                        .write_all(b"-ERR invalid credentials\r\n")
                                        .await;
                                }
                            }
                            "STAT" if authed => {
                                let (count, octets) = {
                                    let guard = state.lock().unwrap();
                                    let mut c = 0usize;
                                    let mut o = 0usize;
                                    for (idx, (_, raw)) in guard.messages.iter().enumerate() {
                                        if !pending_deletes.contains(&idx) {
                                            c += 1;
                                            o += raw.len();
                                        }
                                    }
                                    (c, o)
                                };
                                let reply = format!("+OK {count} {octets}\r\n");
                                let _ = reader.get_mut().write_all(reply.as_bytes()).await;
                            }
                            "NOOP" if authed => {
                                let _ = reader.get_mut().write_all(b"+OK\r\n").await;
                            }
                            "UIDL" if authed => {
                                let listing = {
                                    let guard = state.lock().unwrap();
                                    let mut buf = String::from("+OK unique-id listing follows\r\n");
                                    for (idx, (uidl, _)) in guard.messages.iter().enumerate() {
                                        if !pending_deletes.contains(&idx) {
                                            let msg_num = idx + 1;
                                            buf.push_str(&format!("{msg_num} {uidl}\r\n"));
                                        }
                                    }
                                    buf.push_str(".\r\n");
                                    buf
                                };
                                let _ = reader.get_mut().write_all(listing.as_bytes()).await;
                            }
                            "RETR" if authed => {
                                let payload = arg.parse::<usize>().ok().and_then(|num| {
                                    let idx = num.checked_sub(1)?;
                                    if pending_deletes.contains(&idx) {
                                        return None;
                                    }
                                    let guard = state.lock().unwrap();
                                    guard.messages.get(idx).map(|(_, raw)| raw.clone())
                                });
                                if let Some(raw) = payload {
                                    let header = format!("+OK {} octets\r\n", raw.len());
                                    let _ = reader.get_mut().write_all(header.as_bytes()).await;
                                    let stuffed = dot_stuff_bytes(&raw);
                                    let _ = reader.get_mut().write_all(&stuffed).await;
                                } else {
                                    let _ = reader
                                        .get_mut()
                                        .write_all(b"-ERR no such message\r\n")
                                        .await;
                                }
                            }
                            "DELE" if authed => {
                                let valid = arg.parse::<usize>().ok().and_then(|num| {
                                    let idx = num.checked_sub(1)?;
                                    let guard = state.lock().unwrap();
                                    (idx < guard.messages.len() && !pending_deletes.contains(&idx))
                                        .then_some(idx)
                                });
                                if let Some(idx) = valid {
                                    pending_deletes.insert(idx);
                                    let _ = reader
                                        .get_mut()
                                        .write_all(b"+OK marked for deletion\r\n")
                                        .await;
                                } else {
                                    let _ = reader
                                        .get_mut()
                                        .write_all(b"-ERR no such message\r\n")
                                        .await;
                                }
                            }
                            "QUIT" => {
                                if authed && !pending_deletes.is_empty() {
                                    let mut guard = state.lock().unwrap();
                                    let mut keep = Vec::with_capacity(guard.messages.len());
                                    for (idx, item) in guard.messages.drain(..).enumerate() {
                                        if !pending_deletes.contains(&idx) {
                                            keep.push(item);
                                        }
                                    }
                                    guard.messages = keep;
                                }
                                let _ = reader.get_mut().write_all(b"+OK bye\r\n").await;
                                break;
                            }
                            _ => {
                                let _ = reader
                                    .get_mut()
                                    .write_all(b"-ERR unsupported or unauthenticated\r\n")
                                    .await;
                            }
                        }
                    }
                });
            }
        });
        (port, handle)
    }

    fn sample_email(subject: &str, body_line: &str) -> Vec<u8> {
        format!(
            "From: Sender <sender@example.com>\r\n\
             To: Receiver <receiver@example.com>\r\n\
             Subject: {subject}\r\n\
             Date: Tue, 15 Dec 2026 12:00:00 +0000\r\n\
             Message-ID: <{subject}@example.com>\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\n\
             {body_line}\r\n"
        )
        .into_bytes()
    }

    #[tokio::test]
    async fn sync_deduplicates_on_second_pass_and_trash_commits_dele_with_quit() {
        let state = Arc::new(Mutex::new(MockPop3State {
            username: "alice".to_string(),
            password: "secret".to_string(),
            messages: vec![
                (
                    "uidl-1".to_string(),
                    sample_email("first", ".dot-leading line"),
                ),
                ("uidl-2".to_string(), sample_email("second", "Second body")),
            ],
            commands: Vec::new(),
        }));

        let (port, server) = spawn_mock_pop3_server(Arc::clone(&state)).await;
        let config = Pop3Config::new("127.0.0.1", port, "alice", "secret")
            .with_tls_mode(Pop3TlsMode::None)
            .with_leave_on_server(true);
        let mut provider = Pop3Provider::new(AccountId::new(), config);

        provider.authenticate().await.unwrap();

        let labels = provider.sync_labels().await.unwrap();
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].provider_id, "INBOX");
        assert_eq!(labels[0].kind, LabelKind::System);
        assert_eq!(labels[0].role, Some(Role::Inbox));

        let first_batch = provider.sync_messages(&SyncCursor::empty()).await.unwrap();
        assert_eq!(first_batch.upserted.len(), 2);
        assert!(first_batch.deleted_provider_ids.is_empty());
        assert!(!first_batch.has_more);
        assert_eq!(
            first_batch.upserted[0]
                .body
                .text_plain
                .as_deref()
                .map(str::trim),
            Some(".dot-leading line")
        );

        {
            let mut guard = state.lock().unwrap();
            assert!(!guard.commands.iter().any(|c| c.starts_with("DELE")));
            guard.commands.clear();
        }

        let second_batch = provider
            .sync_messages(&first_batch.next_cursor)
            .await
            .unwrap();
        assert!(second_batch.upserted.is_empty());
        assert!(second_batch.deleted_provider_ids.is_empty());
        {
            let mut guard = state.lock().unwrap();
            assert!(guard.commands.iter().any(|c| c == "UIDL"));
            assert!(!guard.commands.iter().any(|c| c.starts_with("RETR")));
            guard.commands.clear();
        }

        provider
            .apply_mutation(
                "mut-1",
                &Mutation::Trash {
                    provider_message_id: "uidl-1".to_string(),
                },
            )
            .await
            .unwrap();
        {
            let guard = state.lock().unwrap();
            assert!(guard.commands.iter().any(|c| c == "UIDL"));
            assert!(guard.commands.iter().any(|c| c == "DELE 1"));
            assert!(guard.commands.iter().any(|c| c == "QUIT"));
            assert_eq!(guard.messages.len(), 1);
            assert_eq!(guard.messages[0].0, "uidl-2");
        }

        let third_batch = provider
            .sync_messages(&second_batch.next_cursor)
            .await
            .unwrap();
        assert!(third_batch.upserted.is_empty());
        assert_eq!(third_batch.deleted_provider_ids, vec!["uidl-1"]);

        let missing_err = provider
            .apply_mutation(
                "mut-2",
                &Mutation::Trash {
                    provider_message_id: "uidl-1".to_string(),
                },
            )
            .await
            .expect_err("trashing an absent UIDL must return NotFound");
        assert!(matches!(missing_err, MxrError::NotFound(_)));

        assert!(provider
            .apply_mutation(
                "mut-3",
                &Mutation::SetRead {
                    provider_message_id: "uidl-2".to_string(),
                    read: true,
                },
            )
            .await
            .is_ok());
        assert!(provider
            .apply_mutation(
                "mut-4",
                &Mutation::SetStarred {
                    provider_message_id: "uidl-2".to_string(),
                    starred: true,
                },
            )
            .await
            .is_ok());
        assert!(matches!(
            provider
                .apply_mutation(
                    "mut-5",
                    &Mutation::ModifyLabels {
                        provider_message_id: "uidl-2".to_string(),
                        add: vec!["Work".to_string()],
                        remove: vec![],
                    },
                )
                .await,
            Err(MxrError::Unsupported(_))
        ));
        assert!(matches!(
            provider
                .apply_mutation(
                    "mut-6",
                    &Mutation::SetKeywords {
                        provider_message_id: "uidl-2".to_string(),
                        add: vec!["$Important".to_string()],
                        remove: vec![],
                    },
                )
                .await,
            Err(MxrError::Unsupported(_))
        ));

        server.abort();
    }

    #[tokio::test]
    async fn delete_on_fetch_mode_sends_dele_and_does_not_emit_vanished_uidls() {
        let state = Arc::new(Mutex::new(MockPop3State {
            username: "alice".to_string(),
            password: "secret".to_string(),
            messages: vec![("uidl-a".to_string(), sample_email("hello", "Body A"))],
            commands: Vec::new(),
        }));

        let (port, server) = spawn_mock_pop3_server(Arc::clone(&state)).await;
        let config = Pop3Config::new("127.0.0.1", port, "alice", "secret")
            .with_tls_mode(Pop3TlsMode::None)
            .with_leave_on_server(false);
        let provider = Pop3Provider::new(AccountId::new(), config);

        let first = provider.sync_messages(&SyncCursor::empty()).await.unwrap();
        assert_eq!(first.upserted.len(), 1);
        assert!(first.deleted_provider_ids.is_empty());
        {
            let guard = state.lock().unwrap();
            assert!(guard.messages.is_empty());
            assert!(guard.commands.iter().any(|c| c == "DELE 1"));
        }

        let second = provider.sync_messages(&first.next_cursor).await.unwrap();
        assert!(second.upserted.is_empty());
        assert!(second.deleted_provider_ids.is_empty());

        server.abort();
    }

    #[derive(Debug, Default)]
    struct TestHold(Mutex<BTreeSet<String>>);

    #[async_trait]
    impl DeleteHold for TestHold {
        async fn held(&self, uidls: &BTreeSet<String>) -> Result<BTreeSet<String>, MxrError> {
            Ok(uidls
                .intersection(&self.0.lock().unwrap())
                .cloned()
                .collect())
        }
    }

    #[tokio::test]
    async fn a_held_message_stays_on_the_server_until_its_attachments_are_saved() {
        let state = Arc::new(Mutex::new(MockPop3State {
            username: "alice".to_string(),
            password: "secret".to_string(),
            messages: vec![
                ("files".to_string(), TWO_FILES.as_bytes().to_vec()),
                ("plain".to_string(), sample_email("hello", "Body A")),
            ],
            commands: Vec::new(),
        }));
        let on_server = || {
            let guard = state.lock().unwrap();
            guard
                .messages
                .iter()
                .map(|(uidl, _)| uidl.clone())
                .collect::<Vec<_>>()
        };
        let (port, server) = spawn_mock_pop3_server(Arc::clone(&state)).await;
        let config = Pop3Config::new("127.0.0.1", port, "alice", "secret")
            .with_tls_mode(Pop3TlsMode::None)
            .with_leave_on_server(false);
        let hold = Arc::new(TestHold(Mutex::new(BTreeSet::from(["files".to_string()]))));
        let provider = Pop3Provider::new(AccountId::new(), config.clone())
            .with_delete_hold(Arc::clone(&hold) as Arc<dyn DeleteHold>);

        let first = provider.sync_messages(&SyncCursor::empty()).await.unwrap();
        assert_eq!(first.upserted.len(), 2);
        assert_eq!(on_server(), ["files"]);

        let second = provider.sync_messages(&first.next_cursor).await.unwrap();
        assert!(second.upserted.is_empty());
        assert_eq!(on_server(), ["files"]);
        assert_eq!(
            provider.fetch_attachment("files", "2").await.unwrap(),
            b"one"
        );

        hold.0.lock().unwrap().clear();
        let third = provider.sync_messages(&second.next_cursor).await.unwrap();
        assert!(on_server().is_empty());
        assert!(third.deleted_provider_ids.is_empty());
        let fourth = provider.sync_messages(&third.next_cursor).await.unwrap();
        assert!(fourth.deleted_provider_ids.is_empty());

        server.abort();
    }

    #[tokio::test]
    async fn held_messages_follow_the_settings_after_the_hold_is_gone() {
        for leave_on_server in [false, true] {
            let state = Arc::new(Mutex::new(MockPop3State {
                username: "alice".to_string(),
                password: "secret".to_string(),
                messages: vec![
                    ("files".to_string(), TWO_FILES.as_bytes().to_vec()),
                    ("kept-earlier".to_string(), sample_email("old", "Old")),
                ],
                commands: Vec::new(),
            }));
            let (port, server) = spawn_mock_pop3_server(Arc::clone(&state)).await;
            let config = Pop3Config::new("127.0.0.1", port, "alice", "secret")
                .with_tls_mode(Pop3TlsMode::None)
                .with_leave_on_server(leave_on_server);
            let cursor = Pop3Cursor::new(BTreeSet::from([
                "files".to_string(),
                "kept-earlier".to_string(),
            ]))
            .with_pending_delete(BTreeSet::from(["files".to_string()]))
            .encode();

            let batch = Pop3Provider::new(AccountId::new(), config)
                .sync_messages(&cursor)
                .await
                .unwrap();

            let left = state.lock().unwrap().messages.len();
            assert_eq!(left, if leave_on_server { 2 } else { 1 });
            assert!(batch.deleted_provider_ids.is_empty());
            assert!(Pop3Cursor::decode(&batch.next_cursor)
                .unwrap()
                .pending_delete()
                .is_empty());
            server.abort();
        }
    }

    const TWO_FILES: &str = concat!(
        "Subject: Two files\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"b\"\r\n\r\n",
        "--b\r\nContent-Type: text/plain\r\n\r\nHi\r\n",
        "--b\r\nContent-Type: application/octet-stream\r\n",
        "Content-Disposition: attachment; filename=\"one\"\r\n",
        "Content-Transfer-Encoding: base64\r\n\r\nb25l\r\n",
        "--b\r\nContent-Type: application/octet-stream\r\n",
        "Content-Disposition: attachment; filename=\"two\"\r\n",
        "Content-Transfer-Encoding: base64\r\n\r\ndHdv\r\n",
        "--b--\r\n",
    );

    #[tokio::test]
    async fn attachments_of_one_message_share_one_download() {
        let state = Arc::new(Mutex::new(MockPop3State {
            username: "alice".to_string(),
            password: "secret".to_string(),
            messages: vec![("uidl-a".to_string(), TWO_FILES.as_bytes().to_vec())],
            commands: Vec::new(),
        }));
        let (port, server) = spawn_mock_pop3_server(Arc::clone(&state)).await;
        let config =
            Pop3Config::new("127.0.0.1", port, "alice", "secret").with_tls_mode(Pop3TlsMode::None);
        let provider = Pop3Provider::new(AccountId::new(), config);

        assert_eq!(
            provider.fetch_attachment("uidl-a", "2").await.unwrap(),
            b"one"
        );
        assert_eq!(
            provider.fetch_attachment("uidl-a", "3").await.unwrap(),
            b"two"
        );

        let commands = state.lock().unwrap().commands.clone();
        assert_eq!(commands.iter().filter(|c| *c == "RETR 1").count(), 1);
        server.abort();
    }

    #[tokio::test]
    async fn refuses_non_loopback_plaintext_connection() {
        let config = Pop3Config::new("pop.example.com", 110, "alice", "secret")
            .with_tls_mode(Pop3TlsMode::None);
        let mut provider = Pop3Provider::new(AccountId::new(), config);
        let err = provider
            .authenticate()
            .await
            .expect_err("plaintext to remote host must be refused");
        assert!(matches!(err, MxrError::Provider(_)));
        assert!(err.to_string().contains("loopback"));
    }
}

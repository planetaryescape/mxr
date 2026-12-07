#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "IMAP tests unwrap fixture setup for direct failures"
    )
)]

pub mod config;
mod cursor;
pub mod error;
pub mod folders;
mod generic_backfill;
#[cfg(test)]
mod generic_backfill_tests;
pub mod parse;
pub mod session;
pub mod transport;
pub mod types;

use async_trait::async_trait;
use config::ImapConfig;
use cursor::{
    GmailChangesCursor, GmailDeltaState, GmailListedCursor, ImapBackfillCursor, ImapCursor,
    ImapFolderBackfill,
};
use futures::stream::{self, StreamExt, TryStreamExt};
use mxr_core::id::AccountId;
use mxr_core::provider::MailSyncProvider;
use mxr_core::types::*;
pub use session::XOAuth2ImapSessionFactory;
use session::{ImapSessionFactory, RealImapSessionFactory};
use std::collections::{HashMap, HashSet};
use tracing::{debug, warn};

use crate::types::{FolderInfo, ImapCapabilities, MailboxInfo};

const IMAP_FETCH_UID_BATCH_SIZE: usize = 100;
const GMAIL_ALL_MAIL_SYNC_PAGE_UID_SPAN: u32 = 500;
const GMAIL_CHANGES_PAGE_MESSAGES: usize = 500;
/// Most removed All Mail UIDs one Gmail delta lists. Each is a provider id
/// the store looks up, so a sparse UID span is walked over several deltas.
const GMAIL_REMOVALS_PER_DELTA: usize = 100_000;

struct DeltaFolderSyncResult {
    folder_index: usize,
    mailbox: ImapMailboxCursor,
    synced: Vec<SyncedMessage>,
    deleted_provider_ids: Vec<String>,
    uid_validity_changed: bool,
}

struct CollectSyncedMessages<'a> {
    mailbox: &'a str,
    expected_uid_validity: u32,
    uid_set: &'a str,
    query: &'a str,
    min_uid: u32,
    seen_uids: &'a mut HashSet<u32>,
    account_id: &'a AccountId,
    receiver: parse::ImapReceiver,
    synced: &'a mut Vec<SyncedMessage>,
    /// Lowest UID in the batch that failed to parse. The caller floors the
    /// persisted `uid_next` to this so the next delta re-fetches it, instead
    /// of the cursor silently advancing past a message that never persisted.
    min_failed_uid: &'a mut Option<u32>,
    retry: Option<FetchRetry<'a>>,
}

struct FetchRetry<'a> {
    requested_uids: &'a [u32],
    /// UIDs to keep on the retry list: those that failed to parse, and those
    /// whose own fetch stayed malformed. Both count as seen, so the
    /// changed-mail page of the same delta doesn't fetch them again.
    failed_uids: &'a mut Vec<u32>,
}

pub struct ImapProvider {
    account_id: AccountId,
    config: ImapConfig,
    trash_folder: String,
    max_connections: usize,
    session_factory: Box<dyn ImapSessionFactory>,
    receiver: parse::ImapReceiver,
    receiver_verifier: mxr_mail_parse::receiver_arc::ReceiverVerifier,
}

impl ImapProvider {
    pub fn new(account_id: AccountId, config: ImapConfig) -> Self {
        let max_connections = config.max_connections;
        let session_factory = Box::new(RealImapSessionFactory::new(config.clone()));
        let receiver = parse::ImapReceiver::from_config(&config);
        Self {
            account_id,
            config,
            trash_folder: "Trash".to_string(),
            max_connections,
            session_factory,
            receiver,
            receiver_verifier: Default::default(),
        }
    }

    pub fn with_session_factory(
        account_id: AccountId,
        config: ImapConfig,
        session_factory: Box<dyn ImapSessionFactory>,
    ) -> Self {
        let receiver = parse::ImapReceiver::from_config(&config);
        Self {
            account_id,
            trash_folder: "Trash".to_string(),
            max_connections: config.max_connections,
            config,
            session_factory,
            receiver,
            receiver_verifier: Default::default(),
        }
    }

    pub fn with_trash_folder(mut self, folder: String) -> Self {
        self.trash_folder = folder;
        self
    }

    fn build_imap_cursor(
        mailboxes: Vec<ImapMailboxCursor>,
        capabilities: &ImapCapabilities,
    ) -> SyncCursor {
        ImapCursor::new(mailboxes, Some(Self::capability_state(capabilities))).encode()
    }

    fn syncable_folders(folders: &[FolderInfo]) -> Vec<FolderInfo> {
        let folders: Vec<FolderInfo> = folders
            .iter()
            .filter(|folder| folder.special_use.as_deref() != Some("\\All"))
            .cloned()
            .collect();

        if folders.is_empty() {
            vec![FolderInfo {
                name: "INBOX".to_string(),
                special_use: Some("\\Inbox".to_string()),
                ..Default::default()
            }]
        } else {
            folders
        }
    }

    fn gmail_all_mail_folder(folders: &[FolderInfo]) -> Option<FolderInfo> {
        folders
            .iter()
            .find(|folder| folder.special_use.as_deref() == Some("\\All"))
            .or_else(|| {
                folders.iter().find(|folder| {
                    let name = folder.name.to_ascii_lowercase();
                    name.ends_with("/all mail")
                        || name.ends_with("/all mails")
                        || name == "all mail"
                        || name == "[gmail]/all mail"
                        || name == "[google mail]/all mail"
                })
            })
            .cloned()
    }

    fn gmail_fetch_query() -> &'static str {
        "(FLAGS INTERNALDATE X-GM-LABELS X-GM-MSGID X-GM-THRID BODY.PEEK[] RFC822.SIZE)"
    }

    fn imap_fetch_query() -> &'static str {
        "(FLAGS INTERNALDATE BODY.PEEK[] RFC822.SIZE)"
    }

    fn capability_state(capabilities: &ImapCapabilities) -> ImapCapabilityState {
        ImapCapabilityState {
            move_ext: capabilities.move_ext,
            uidplus: capabilities.uidplus,
            idle: capabilities.idle,
            condstore: capabilities.condstore,
            qresync: capabilities.qresync,
            namespace: capabilities.namespace,
            list_status: capabilities.list_status,
            utf8_accept: capabilities.utf8_accept,
            imap4rev2: capabilities.imap4rev2,
            x_gm_ext_1: capabilities.x_gm_ext_1,
        }
    }

    fn resolve_folder_for_label(label: &str, folders: &[FolderInfo]) -> Option<String> {
        let label_upper = label.to_ascii_uppercase();
        let special_use = match label_upper.as_str() {
            "INBOX" => Some("\\Inbox"),
            "SENT" => Some("\\Sent"),
            "DRAFT" | "DRAFTS" => Some("\\Drafts"),
            "TRASH" => Some("\\Trash"),
            "SPAM" => Some("\\Junk"),
            "ARCHIVE" => Some("\\Archive"),
            "ALL" => Some("\\All"),
            _ => None,
        };

        if let Some(special_use) = special_use {
            if let Some(folder) = folders.iter().find(|folder| {
                folder
                    .special_use
                    .as_deref()
                    .is_some_and(|value: &str| value.eq_ignore_ascii_case(special_use))
                    || (special_use == "\\Inbox" && folder.name.eq_ignore_ascii_case("INBOX"))
            }) {
                return Some(folder.name.clone());
            }
        }

        folders
            .iter()
            .find(|folder| folder.name.eq_ignore_ascii_case(label))
            .map(|folder| folder.name.clone())
            .or_else(|| {
                if label_upper == "ALL" || label_upper == "TRASH" {
                    None
                } else {
                    Some(label.to_string())
                }
            })
    }

    /// Resolve the account's Sent folder for APPEND, returning `None` when the
    /// server exposes no Sent folder. Unlike `resolve_folder_for_label("SENT")`,
    /// this never falls back to a synthetic "SENT" mailbox name: an absent Sent
    /// folder must skip the APPEND (best-effort), not target a mailbox that
    /// doesn't exist. Prefers the RFC 6154 `\Sent` special-use, then common
    /// Sent folder names.
    fn resolve_sent_folder(folders: &[FolderInfo]) -> Option<String> {
        folders
            .iter()
            .find(|folder| {
                folder
                    .special_use
                    .as_deref()
                    .is_some_and(|value| value.eq_ignore_ascii_case("\\Sent"))
            })
            .or_else(|| {
                folders.iter().find(|folder| {
                    matches!(
                        folder.name.to_ascii_lowercase().as_str(),
                        "sent" | "sent mail" | "sent messages" | "sent items"
                    )
                })
            })
            .map(|folder| folder.name.clone())
    }

    fn enableable_capabilities(capabilities: &ImapCapabilities) -> Vec<&'static str> {
        let mut enabled = Vec::new();
        if capabilities.qresync {
            enabled.push("QRESYNC");
        }
        if capabilities.condstore && !capabilities.qresync {
            enabled.push("CONDSTORE");
        }
        if capabilities.utf8_accept {
            enabled.push("UTF8=ACCEPT");
        }
        enabled
    }

    async fn enable_session(
        session: &mut dyn session::ImapSession,
        capabilities: &ImapCapabilities,
    ) -> mxr_core::provider::Result<()> {
        let enabled = Self::enableable_capabilities(capabilities);
        session
            .enable(&enabled)
            .await
            .map_err(mxr_core::error::MxrError::from)
    }

    fn known_uid_set(mailbox: &ImapMailboxCursor) -> Option<String> {
        (mailbox.uid_next > 1).then(|| format!("1:{}", mailbox.uid_next - 1))
    }

    /// A UID set for sorted UIDs, with each run written as a range.
    fn uid_set_of(uids: &[u32]) -> String {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for &uid in uids {
            match runs.last_mut() {
                Some((_, end)) if end.checked_add(1) == Some(uid) => *end = uid,
                _ => runs.push((uid, uid)),
            }
        }
        runs.iter()
            .map(|&(start, end)| {
                if start == end {
                    start.to_string()
                } else {
                    format!("{start}:{end}")
                }
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Floor a mailbox cursor's `uid_next` to the lowest UID that failed to
    /// parse this run. Delta only fetches `uid >= uid_next`, so if the cursor
    /// advanced past a message we dropped on a parse error, that message would
    /// never be re-fetched. Flooring makes the next sync retry from there.
    fn floor_uid_next_to_failed(mailbox: &mut ImapMailboxCursor, min_failed_uid: Option<u32>) {
        if let Some(min_failed) = min_failed_uid {
            mailbox.uid_next = mailbox.uid_next.min(min_failed);
        }
    }

    /// The MODSEQ to fetch Gmail's stored mail changes since. A read, a star or
    /// a label change (an archive drops `\Inbox`) raises a message's MODSEQ
    /// but keeps its UID, so fetching from the saved UIDNEXT never sees it.
    fn gmail_changed_since(
        old_mailbox: &ImapMailboxCursor,
        mailbox_info: &MailboxInfo,
        capabilities: &ImapCapabilities,
    ) -> Option<u64> {
        let old_modseq = old_mailbox.highest_modseq?;
        (capabilities.condstore
            && old_mailbox.uid_next > 1
            && mailbox_info
                .highest_modseq
                .is_some_and(|modseq| modseq > old_modseq))
        .then_some(old_modseq)
    }

    /// Stored All Mail UIDs the server no longer lists. Deleting a message, or
    /// moving it to Trash or Spam, takes it out of All Mail, and CHANGEDSINCE
    /// never reports that. Only UIDs above the lowest one listed count: with
    /// Gmail's IMAP folder size limit on, All Mail lists only the newest
    /// messages, and the older ones are still in Gmail. A failed search, an
    /// empty one, or one listing fewer messages than SELECT's EXISTS removes
    /// nothing: async-imap returns what it has read when the server refuses a
    /// search or the connection ends early.
    ///
    /// UIDs never come back, so when the search lists as many UIDs as the last
    /// one did between its lowest UID and the UIDNEXT it searched below, and
    /// the same lowest UID, none of that mail has left: only the UIDs that
    /// arrived since are diffed, not every gap in the UID span again.
    ///
    /// A delta lists at most `GMAIL_REMOVALS_PER_DELTA` removed UIDs. With more
    /// left, the UIDNEXT it keeps is the one after the last UID it listed, and
    /// the next delta goes on from there as after an unchanged search; if mail
    /// left below it meanwhile, the counts differ and the walk starts again.
    /// Returns the removed UIDs in order, what to keep for the next delta (a
    /// search that fails keeps the last one's), and whether UIDs are left to
    /// diff.
    async fn gmail_uids_gone_from_all_mail(
        session: &mut dyn session::ImapSession,
        mailbox: &str,
        old_uid_next: u32,
        exists: u32,
        previous: Option<GmailListedCursor>,
    ) -> (Vec<u32>, Option<GmailListedCursor>, bool) {
        if old_uid_next <= 1 {
            return (Vec::new(), previous, false);
        }
        let listed = match session.uid_search("ALL").await {
            Ok(listed) => listed,
            Err(error) => {
                warn!(
                    mailbox = %mailbox,
                    error = %error,
                    "Gmail All Mail search failed; removing nothing"
                );
                return (Vec::new(), previous, false);
            }
        };
        if listed.is_empty() || listed.len() < exists as usize {
            warn!(
                mailbox = %mailbox,
                listed = listed.len(),
                exists,
                "Gmail All Mail search listed fewer messages than SELECT; removing nothing"
            );
            return (Vec::new(), previous, false);
        }
        let lowest = listed.iter().copied().min().unwrap_or(1);
        let listed: HashSet<u32> = listed.into_iter().collect();
        let listed_below = |below: u32| {
            u32::try_from(
                listed
                    .iter()
                    .filter(|&&uid| uid >= lowest && uid < below)
                    .count(),
            )
            .unwrap_or(u32::MAX)
        };
        let first = previous
            .filter(|previous| {
                previous.lowest == lowest
                    && previous.below <= old_uid_next
                    && listed_below(previous.below) == previous.count
            })
            .map_or(lowest, |previous| previous.below)
            .max(lowest.saturating_add(1));
        let mut gone = Vec::new();
        let mut below = old_uid_next;
        for uid in (first..old_uid_next).filter(|uid| !listed.contains(uid)) {
            gone.push(uid);
            if gone.len() == GMAIL_REMOVALS_PER_DELTA {
                below = uid.saturating_add(1);
                break;
            }
        }
        let now = GmailListedCursor {
            lowest,
            below,
            count: listed_below(below),
        };
        (gone, Some(now), below < old_uid_next)
    }

    fn fetch_query_for_changed_since(modseq: u64) -> String {
        format!("(FLAGS INTERNALDATE BODY.PEEK[] RFC822.SIZE) (CHANGEDSINCE {modseq})")
    }

    async fn append_fetched_messages(
        &self,
        fetched: &[types::FetchedMessage],
        request: &mut CollectSyncedMessages<'_>,
    ) {
        for msg in fetched {
            if msg.uid < request.min_uid || !request.seen_uids.insert(msg.uid) {
                continue;
            }
            match parse::imap_fetch_from_receiver(
                msg,
                request.mailbox,
                request.account_id,
                request.receiver,
            ) {
                Ok(mut sm) => {
                    if matches!(request.receiver, parse::ImapReceiver::Gmail) {
                        if let Some(raw) = &msg.body {
                            sm.arrival = self
                                .receiver_verifier
                                .verify(
                                    raw,
                                    &sm.envelope.from.email,
                                    mxr_mail_parse::receiver_arc::ReceiverPolicy {
                                        sealer: "google.com",
                                        authserv_id: "mx.google.com",
                                    },
                                )
                                .await;
                        }
                    }
                    request.synced.push(sm);
                }
                Err(e) => {
                    warn!(
                        mailbox = %request.mailbox,
                        uid = msg.uid,
                        error = %e,
                        "Failed to parse IMAP message"
                    );
                    *request.min_failed_uid = Some(
                        request
                            .min_failed_uid
                            .map_or(msg.uid, |uid| uid.min(msg.uid)),
                    );
                    if let Some(retry) = request.retry.as_mut() {
                        retry.failed_uids.push(msg.uid);
                    }
                }
            }
        }
    }

    async fn selected_session(
        &self,
        mailbox: &str,
        capabilities: &ImapCapabilities,
        expected_uid_validity: u32,
    ) -> mxr_core::provider::Result<Box<dyn session::ImapSession>> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        Self::enable_session(&mut *session, capabilities).await?;
        let mailbox_info = session
            .select(mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let new = mailbox_info.require_uid_validity(mailbox)?.uid_validity;
        if new != expected_uid_validity {
            return Err(error::ImapProviderError::UidValidityChanged {
                old: expected_uid_validity,
                new,
            }
            .into());
        }
        Ok(session)
    }

    async fn collect_synced_messages(
        &self,
        mut session: Box<dyn session::ImapSession>,
        capabilities: &ImapCapabilities,
        mut request: CollectSyncedMessages<'_>,
    ) -> mxr_core::provider::Result<Box<dyn session::ImapSession>> {
        match session.uid_fetch(request.uid_set, request.query).await {
            Ok(fetched) => {
                self.append_fetched_messages(&fetched, &mut request).await;
                return Ok(session);
            }
            Err(error) if error.is_malformed_fetch_response() => {
                warn!(
                    mailbox = %request.mailbox,
                    uid_set = %request.uid_set,
                    "IMAP FETCH response was malformed; reconnecting to isolate the bad message"
                );
            }
            Err(error) => return Err(mxr_core::error::MxrError::from(error)),
        }

        // A framing error leaves unread body bytes in the parser buffer. Drop
        // the socket before doing anything else so they cannot be interpreted
        // as responses to the recovery commands.
        drop(session);
        let mut session = self
            .selected_session(request.mailbox, capabilities, request.expected_uid_validity)
            .await?;
        let uids = if let Some(retry) = &request.retry {
            retry.requested_uids.to_vec()
        } else {
            let mut uids = session
                .uid_search(&format!("UID {}", request.uid_set))
                .await
                .map_err(mxr_core::error::MxrError::from)?;
            uids.sort_unstable();
            uids.dedup();
            uids
        };

        if uids.is_empty() {
            warn!(
                mailbox = %request.mailbox,
                uid_set = %request.uid_set,
                "No messages remained after reconnecting from malformed IMAP FETCH"
            );
            return Ok(session);
        }

        let mut skipped_uids = Vec::new();
        for uid in uids {
            match session.uid_fetch(&uid.to_string(), request.query).await {
                Ok(fetched) => self.append_fetched_messages(&fetched, &mut request).await,
                Err(error) if error.is_malformed_fetch_response() => {
                    skipped_uids.push(uid);
                    if let Some(retry) = request.retry.as_mut() {
                        retry.failed_uids.push(uid);
                        request.seen_uids.insert(uid);
                    }
                    drop(session);
                    session = self
                        .selected_session(
                            request.mailbox,
                            capabilities,
                            request.expected_uid_validity,
                        )
                        .await?;
                }
                Err(error) => return Err(mxr_core::error::MxrError::from(error)),
            }
        }

        if !skipped_uids.is_empty() {
            warn!(
                mailbox = %request.mailbox,
                ?skipped_uids,
                "Skipped messages whose IMAP literal lengths were malformed"
            );
        }

        Ok(session)
    }

    async fn delete_selected_message(
        session: &mut dyn session::ImapSession,
        uid: &str,
        capabilities: &ImapCapabilities,
    ) -> mxr_core::provider::Result<()> {
        // Bare EXPUNGE deletes EVERY \Deleted message in the mailbox, not just
        // the one we marked. Refuse to delete unless the server advertises
        // UIDPLUS (RFC 4315) so we can target a specific UID. Callers should
        if !capabilities.uidplus {
            return Err(mxr_core::MxrError::Provider(
                "IMAP delete refused: server does not advertise UIDPLUS (RFC 4315). \
                 Bare EXPUNGE would delete every \\Deleted message in the mailbox. \
                 Configure a Trash folder so mxr can MOVE instead, or use a server \
                 that supports UIDPLUS."
                    .into(),
            ));
        }

        session
            .uid_store(uid, "+FLAGS (\\Deleted)")
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        session
            .uid_expunge(uid)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        Ok(())
    }

    async fn move_selected_message(
        session: &mut dyn session::ImapSession,
        uid: &str,
        target_folder: &str,
        capabilities: &ImapCapabilities,
    ) -> mxr_core::provider::Result<()> {
        if capabilities.move_ext {
            session
                .uid_move(uid, target_folder)
                .await
                .map_err(mxr_core::error::MxrError::from)?;
        } else {
            if !capabilities.uidplus {
                return Err(mxr_core::error::MxrError::Provider(
                    "IMAP move refused: server advertises neither MOVE (RFC 6851) nor \
                     UIDPLUS (RFC 4315). A COPY without a UID-targeted expunge would \
                     duplicate the message on retry. Use a server that supports MOVE or \
                     UIDPLUS."
                        .into(),
                ));
            }
            session
                .uid_copy(uid, target_folder)
                .await
                .map_err(mxr_core::error::MxrError::from)?;
            Self::delete_selected_message(session, uid, capabilities).await?;
        }

        Ok(())
    }

    async fn assert_mutable_folder(&self, folder_name: &str) -> mxr_core::provider::Result<()> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let _ = session.logout().await;

        let is_special_use = folders
            .iter()
            .find(|folder| folder.name == folder_name)
            .is_some_and(|folder| {
                folder.special_use.is_some() || folder.name.eq_ignore_ascii_case("inbox")
            });

        if is_special_use {
            return Err(mxr_core::error::MxrError::Provider(
                "Cannot modify IMAP system folders".to_string(),
            ));
        }

        Ok(())
    }

    async fn initial_sync(&self) -> mxr_core::provider::Result<SyncBatch> {
        debug!("Starting IMAP initial sync for account {}", self.account_id);

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        debug!(?capabilities, "IMAP server capabilities");
        Self::enable_session(&mut *session, &capabilities).await?;

        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        if capabilities.x_gm_ext_1 {
            if let Some(all_mail) = Self::gmail_all_mail_folder(&folders) {
                let _ = session.logout().await;
                return self
                    .initial_gmail_all_mail_sync(all_mail, capabilities)
                    .await;
            }
            warn!("Gmail IMAP extension advertised but no All Mail folder was discovered; falling back to folder sync");
        }
        let sync_folders = Self::syncable_folders(&folders);
        self.generic_backfill_page(session, capabilities, sync_folders, None)
            .await
    }

    async fn initial_gmail_all_mail_sync(
        &self,
        all_mail: FolderInfo,
        capabilities: ImapCapabilities,
    ) -> mxr_core::provider::Result<SyncBatch> {
        debug!(
            mailbox = %all_mail.name,
            "Starting Gmail-over-IMAP initial sync from All Mail"
        );
        let session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        self.gmail_all_mail_page(session, capabilities, &all_mail.name, None)
            .await
    }

    async fn continue_gmail_backfill(
        &self,
        backfill: &ImapBackfillCursor,
    ) -> mxr_core::provider::Result<SyncBatch> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        self.gmail_all_mail_page(
            session,
            capabilities,
            &backfill.mailbox.mailbox,
            Some(backfill),
        )
        .await
    }

    async fn gmail_all_mail_page(
        &self,
        mut session: Box<dyn session::ImapSession>,
        capabilities: ImapCapabilities,
        mailbox_name: &str,
        backfill: Option<&ImapBackfillCursor>,
    ) -> mxr_core::provider::Result<SyncBatch> {
        Self::enable_session(&mut *session, &capabilities).await?;

        let mailbox_info = session
            .select(mailbox_name)
            .await
            .and_then(|info| info.require_uid_validity(mailbox_name))
            .map_err(mxr_core::error::MxrError::from)?;
        let mailbox = ImapMailboxCursor {
            mailbox: mailbox_name.to_string(),
            uid_validity: mailbox_info.uid_validity,
            uid_next: mailbox_info.uid_next,
            highest_modseq: mailbox_info.highest_modseq,
        };

        let (start_uid, fixed_end_uid, mut min_failed_uid) = match backfill {
            Some(backfill) if mailbox.uid_validity == backfill.mailbox.uid_validity => (
                backfill.next_uid,
                Some(backfill.end_uid),
                backfill.min_failed_uid,
            ),
            Some(backfill) => {
                warn!(
                    mailbox = %mailbox_name,
                    old = backfill.mailbox.uid_validity,
                    new = mailbox.uid_validity,
                    "UIDVALIDITY changed during Gmail All Mail backfill; restarting backfill"
                );
                (1, None, None)
            }
            None => (1, None, None),
        };
        let current_end_uid = mailbox.uid_next.saturating_sub(1);
        let end_uid = fixed_end_uid.map_or(current_end_uid, |fixed| fixed.min(current_end_uid));
        let mut synced = Vec::new();
        let page_end = start_uid
            .saturating_add(GMAIL_ALL_MAIL_SYNC_PAGE_UID_SPAN - 1)
            .min(end_uid);

        if start_uid <= page_end && mailbox_info.exists > 0 {
            let uid_set = format!("{start_uid}:{page_end}");
            let mut seen_uids = HashSet::new();
            session = self
                .collect_synced_messages(
                    session,
                    &capabilities,
                    CollectSyncedMessages {
                        mailbox: mailbox_name,
                        expected_uid_validity: mailbox.uid_validity,
                        uid_set: &uid_set,
                        query: Self::gmail_fetch_query(),
                        min_uid: start_uid,
                        seen_uids: &mut seen_uids,
                        account_id: &self.account_id,
                        receiver: self.receiver,
                        synced: &mut synced,
                        min_failed_uid: &mut min_failed_uid,
                        retry: None,
                    },
                )
                .await?;
        }

        let _ = session.logout().await;
        let has_more = page_end < end_uid;
        let next_cursor = if has_more {
            ImapCursor::new_backfill(
                mailbox,
                page_end.saturating_add(1),
                end_uid,
                true,
                min_failed_uid,
                Some(Self::capability_state(&capabilities)),
            )
            .encode()
        } else {
            let mut completed_mailbox = mailbox;
            if fixed_end_uid.is_some() {
                completed_mailbox.uid_next = end_uid.saturating_add(1);
            }
            Self::floor_uid_next_to_failed(&mut completed_mailbox, min_failed_uid);
            Self::build_imap_cursor(vec![completed_mailbox], &capabilities)
        };

        Ok(SyncBatch {
            upserted: synced,
            deleted_provider_ids: vec![],
            label_changes: vec![],
            next_cursor,
            has_more,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    async fn delta_sync(
        &self,
        old_mailboxes: &[ImapMailboxCursor],
        gmail: GmailDeltaState,
    ) -> mxr_core::provider::Result<SyncBatch> {
        debug!(
            mailbox_count = old_mailboxes.len(),
            "Starting IMAP delta sync for account {}", self.account_id
        );

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        debug!(?capabilities, "IMAP server capabilities");
        Self::enable_session(&mut *session, &capabilities).await?;

        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        if capabilities.x_gm_ext_1 {
            if let Some(all_mail) = Self::gmail_all_mail_folder(&folders) {
                let _ = session.logout().await;
                return self
                    .delta_gmail_all_mail_sync(old_mailboxes, all_mail, capabilities, gmail)
                    .await;
            }
            warn!("Gmail IMAP extension advertised but no All Mail folder was discovered; falling back to folder sync");
        }
        let sync_folders = Self::syncable_folders(&folders);
        let _ = session.logout().await;
        let old_by_mailbox: HashMap<&str, &ImapMailboxCursor> = old_mailboxes
            .iter()
            .map(|mailbox| (mailbox.mailbox.as_str(), mailbox))
            .collect();

        let folder_concurrency = sync_folders.len().clamp(1, self.max_connections.max(1));
        let mut folder_results = stream::iter(sync_folders.into_iter().enumerate())
            .map(|(folder_index, folder)| {
                let capabilities = capabilities.clone();
                let old_mailbox = old_by_mailbox.get(folder.name.as_str()).copied().cloned();
                async move {
                    self.delta_sync_folder(folder_index, folder, old_mailbox, capabilities)
                        .await
                }
            })
            .buffer_unordered(folder_concurrency)
            .try_collect::<Vec<_>>()
            .await?;
        folder_results.sort_by_key(|result| result.folder_index);

        let mut synced = Vec::new();
        let mut mailboxes = Vec::with_capacity(folder_results.len());
        let mut refetch = Vec::new();
        let mut deleted_provider_ids = Vec::new();
        for result in folder_results {
            if result.uid_validity_changed {
                refetch.push(ImapFolderBackfill::fresh(result.mailbox.mailbox));
            } else {
                mailboxes.push(result.mailbox);
            }
            synced.extend(result.synced);
            deleted_provider_ids.extend(result.deleted_provider_ids);
        }

        debug!("IMAP delta sync complete: {} new messages", synced.len());

        let has_more = !refetch.is_empty();
        let next_cursor = if has_more {
            ImapCursor::new_generic_backfill(
                mailboxes,
                refetch,
                Some(Self::capability_state(&capabilities)),
            )
            .encode()
        } else {
            Self::build_imap_cursor(mailboxes, &capabilities)
        };

        Ok(SyncBatch {
            upserted: synced,
            deleted_provider_ids,
            label_changes: vec![],
            next_cursor,
            has_more,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    fn gmail_refetch_handoff(
        mailbox_name: &str,
        mailbox_info: &MailboxInfo,
        capabilities: &ImapCapabilities,
    ) -> SyncBatch {
        let mailbox = ImapMailboxCursor {
            mailbox: mailbox_name.to_string(),
            uid_validity: mailbox_info.uid_validity,
            uid_next: mailbox_info.uid_next,
            highest_modseq: mailbox_info.highest_modseq,
        };
        let end_uid = mailbox_info.uid_next.saturating_sub(1);
        let has_more = mailbox_info.exists > 0 && end_uid >= 1;
        let next_cursor = if has_more {
            ImapCursor::new_backfill(
                mailbox,
                1,
                end_uid,
                true,
                None,
                Some(Self::capability_state(capabilities)),
            )
            .encode()
        } else {
            Self::build_imap_cursor(vec![mailbox], capabilities)
        };
        SyncBatch {
            upserted: vec![],
            deleted_provider_ids: vec![],
            label_changes: vec![],
            next_cursor,
            has_more,
            threads_changed: vec![],
            remaining_estimate: None,
        }
    }

    async fn delta_gmail_all_mail_sync(
        &self,
        old_mailboxes: &[ImapMailboxCursor],
        all_mail: FolderInfo,
        capabilities: ImapCapabilities,
        GmailDeltaState {
            changes,
            retry_uids,
            listed,
        }: GmailDeltaState,
    ) -> mxr_core::provider::Result<SyncBatch> {
        let Some(old_mailbox) = old_mailboxes
            .iter()
            .find(|mailbox| mailbox.mailbox == all_mail.name)
        else {
            warn!(
                mailbox = %all_mail.name,
                old_mailbox_count = old_mailboxes.len(),
                "No existing Gmail All Mail cursor found; starting canonical All Mail backfill"
            );
            return self
                .initial_gmail_all_mail_sync(all_mail, capabilities)
                .await;
        };

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        Self::enable_session(&mut *session, &capabilities).await?;

        let mailbox_info = session
            .select(&all_mail.name)
            .await
            .and_then(|info| info.require_uid_validity(&all_mail.name))
            .map_err(mxr_core::error::MxrError::from)?;
        if mailbox_info.uid_validity != old_mailbox.uid_validity {
            warn!(
                mailbox = %all_mail.name,
                old = old_mailbox.uid_validity,
                new = mailbox_info.uid_validity,
                "UIDVALIDITY changed, refetching Gmail All Mail page by page"
            );
            let _ = session.logout().await;
            return Ok(Self::gmail_refetch_handoff(
                &all_mail.name,
                &mailbox_info,
                &capabilities,
            ));
        }
        let mut mailbox = ImapMailboxCursor {
            mailbox: all_mail.name.clone(),
            uid_validity: mailbox_info.uid_validity,
            uid_next: mailbox_info.uid_next,
            highest_modseq: mailbox_info.highest_modseq,
        };

        let query = (mailbox_info.uid_next > old_mailbox.uid_next)
            .then(|| format!("{}:*", old_mailbox.uid_next));

        let mut synced = Vec::new();
        let mut min_failed_uid = None;
        let mut unparsed = Vec::new();
        let mut seen_uids = HashSet::new();
        let mut retry_uids = retry_uids;
        let retry_later = retry_uids.split_off(retry_uids.len().min(GMAIL_CHANGES_PAGE_MESSAGES));
        if !retry_uids.is_empty() {
            retry_uids.sort_unstable();
            let uid_set = Self::uid_set_of(&retry_uids);
            session = self
                .collect_synced_messages(
                    session,
                    &capabilities,
                    CollectSyncedMessages {
                        mailbox: &all_mail.name,
                        expected_uid_validity: mailbox.uid_validity,
                        uid_set: &uid_set,
                        query: Self::gmail_fetch_query(),
                        min_uid: 1,
                        seen_uids: &mut seen_uids,
                        account_id: &self.account_id,
                        receiver: self.receiver,
                        synced: &mut synced,
                        min_failed_uid: &mut None,
                        retry: Some(FetchRetry {
                            requested_uids: &retry_uids,
                            failed_uids: &mut unparsed,
                        }),
                    },
                )
                .await?;
        }

        let walk = changes
            .filter(|walk| walk.next_uid <= walk.end_uid)
            .or_else(|| {
                Self::gmail_changed_since(old_mailbox, &mailbox_info, &capabilities).map(|since| {
                    GmailChangesCursor {
                        since,
                        until: mailbox_info.highest_modseq.unwrap_or(since),
                        next_uid: 1,
                        end_uid: old_mailbox.uid_next - 1,
                    }
                })
            });
        let mut walk_left = None;
        if let Some(walk) = walk {
            let changed = session
                .uid_fetch(
                    &format!("{}:{}", walk.next_uid, walk.end_uid),
                    &format!("(UID) (CHANGEDSINCE {})", walk.since),
                )
                .await
                .map_err(mxr_core::error::MxrError::from)?;
            let mut changed: Vec<u32> = changed
                .iter()
                .map(|message| message.uid)
                .filter(|uid| (walk.next_uid..=walk.end_uid).contains(uid))
                .collect();
            changed.sort_unstable();
            changed.dedup();
            let page = &changed[..changed.len().min(GMAIL_CHANGES_PAGE_MESSAGES)];
            let unfetched: Vec<u32> = page
                .iter()
                .copied()
                .filter(|uid| !seen_uids.contains(uid))
                .collect();
            if !unfetched.is_empty() {
                let uid_set = Self::uid_set_of(&unfetched);
                session = self
                    .collect_synced_messages(
                        session,
                        &capabilities,
                        CollectSyncedMessages {
                            mailbox: &all_mail.name,
                            expected_uid_validity: mailbox.uid_validity,
                            uid_set: &uid_set,
                            query: Self::gmail_fetch_query(),
                            min_uid: 1,
                            seen_uids: &mut seen_uids,
                            account_id: &self.account_id,
                            receiver: self.receiver,
                            synced: &mut synced,
                            min_failed_uid: &mut None,
                            retry: Some(FetchRetry {
                                requested_uids: &unfetched,
                                failed_uids: &mut unparsed,
                            }),
                        },
                    )
                    .await?;
            }
            if changed.len() > page.len() {
                walk_left = page.last().map(|&last| GmailChangesCursor {
                    next_uid: last + 1,
                    ..walk
                });
            }
            mailbox.highest_modseq = Some(if walk_left.is_some() {
                walk.since
            } else {
                walk.until
            });
        }
        if let Some(uid_set) = query {
            let min_uid = old_mailbox.uid_next;
            let mut seen_uids = HashSet::new();
            session = self
                .collect_synced_messages(
                    session,
                    &capabilities,
                    CollectSyncedMessages {
                        mailbox: &all_mail.name,
                        expected_uid_validity: mailbox.uid_validity,
                        uid_set: &uid_set,
                        query: Self::gmail_fetch_query(),
                        min_uid,
                        seen_uids: &mut seen_uids,
                        account_id: &self.account_id,
                        receiver: self.receiver,
                        synced: &mut synced,
                        min_failed_uid: &mut min_failed_uid,
                        retry: None,
                    },
                )
                .await?;
        }
        Self::floor_uid_next_to_failed(&mut mailbox, min_failed_uid);
        let (gone, listed, more_removals) = Self::gmail_uids_gone_from_all_mail(
            &mut *session,
            &all_mail.name,
            old_mailbox.uid_next,
            mailbox_info.exists,
            listed,
        )
        .await;
        let is_gone = |uid: u32| gone.binary_search(&uid).is_ok();
        if !gone.is_empty() {
            synced.retain(|message| {
                folders::parse_provider_id(&message.envelope.provider_id)
                    .map_or(true, |(_, uid)| !is_gone(uid))
            });
        }

        let mut queued = HashSet::new();
        let retry_uids: Vec<u32> = retry_later
            .into_iter()
            .chain(unparsed)
            .filter(|&uid| !is_gone(uid) && queued.insert(uid))
            .collect();
        let deleted_provider_ids = gone
            .into_iter()
            .map(|uid| folders::format_provider_id(&all_mail.name, uid))
            .collect();
        let has_more = walk_left.is_some() || more_removals;
        let _ = session.logout().await;
        Ok(SyncBatch {
            upserted: synced,
            deleted_provider_ids,
            label_changes: vec![],
            next_cursor: ImapCursor::new_gmail_delta(
                mailbox,
                Some(Self::capability_state(&capabilities)),
                walk_left,
                retry_uids,
                listed,
            )
            .encode(),
            has_more,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    async fn delta_sync_folder(
        &self,
        folder_index: usize,
        folder: FolderInfo,
        old_mailbox: Option<ImapMailboxCursor>,
        capabilities: ImapCapabilities,
    ) -> mxr_core::provider::Result<DeltaFolderSyncResult> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        Self::enable_session(&mut *session, &capabilities).await?;

        let mut qresync_used = false;
        let mut seen_uids = HashSet::new();
        let mut synced = Vec::new();
        let mut deleted_provider_ids = Vec::new();
        let mut min_failed_uid = None;

        let mailbox_info = if capabilities.qresync {
            match old_mailbox
                .as_ref()
                .and_then(|mailbox| mailbox.highest_modseq.map(|modseq| (mailbox, modseq)))
                .and_then(|(mailbox, modseq)| {
                    Self::known_uid_set(mailbox).map(|known_uids| (mailbox, modseq, known_uids))
                }) {
                Some((old_mailbox, highest_modseq, known_uids)) => {
                    match session
                        .select_qresync(
                            &folder.name,
                            old_mailbox.uid_validity,
                            highest_modseq,
                            &known_uids,
                        )
                        .await
                    {
                        Ok(response) => {
                            let qresync_mailbox = response
                                .mailbox
                                .clone()
                                .require_uid_validity(&folder.name)
                                .map_err(mxr_core::error::MxrError::from)?;
                            qresync_used = true;
                            deleted_provider_ids.extend(
                                response
                                    .vanished
                                    .iter()
                                    .map(|uid| folders::format_provider_id(&folder.name, *uid)),
                            );
                            if !response.changed.is_empty() {
                                let uid_set = response
                                    .changed
                                    .iter()
                                    .map(u32::to_string)
                                    .collect::<Vec<_>>()
                                    .join(",");
                                session = self
                                    .collect_synced_messages(
                                        session,
                                        &capabilities,
                                        CollectSyncedMessages {
                                            mailbox: &folder.name,
                                            expected_uid_validity: qresync_mailbox.uid_validity,
                                            uid_set: &uid_set,
                                            query: Self::imap_fetch_query(),
                                            min_uid: 1,
                                            seen_uids: &mut seen_uids,
                                            account_id: &self.account_id,
                                            receiver: self.receiver,
                                            synced: &mut synced,
                                            min_failed_uid: &mut min_failed_uid,
                                            retry: None,
                                        },
                                    )
                                    .await?;
                            }
                            qresync_mailbox
                        }
                        // A timeout leaves the QRESYNC response mid-flight on
                        // the wire; issuing SELECT on the same session would
                        // parse the late untagged responses as SELECT's reply
                        Err(error) if error.is_timeout() => {
                            return Err(mxr_core::error::MxrError::from(error));
                        }
                        Err(error) => {
                            warn!(
                                mailbox = %folder.name,
                                error = %error,
                                "QRESYNC failed, falling back to SELECT"
                            );
                            session
                                .select(&folder.name)
                                .await
                                .map_err(mxr_core::error::MxrError::from)?
                        }
                    }
                }
                None => session
                    .select(&folder.name)
                    .await
                    .map_err(mxr_core::error::MxrError::from)?,
            }
        } else {
            session
                .select(&folder.name)
                .await
                .map_err(mxr_core::error::MxrError::from)?
        };
        let mailbox_info = mailbox_info
            .require_uid_validity(&folder.name)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut mailbox = ImapMailboxCursor {
            mailbox: folder.name.clone(),
            uid_validity: mailbox_info.uid_validity,
            uid_next: mailbox_info.uid_next,
            highest_modseq: mailbox_info.highest_modseq,
        };

        if let Some(old_mailbox) = old_mailbox
            .as_ref()
            .filter(|old| old.uid_validity != mailbox_info.uid_validity)
        {
            warn!(
                mailbox = %folder.name,
                old = old_mailbox.uid_validity,
                new = mailbox_info.uid_validity,
                "UIDVALIDITY changed, refetching the mailbox page by page"
            );
            let _ = session.logout().await;
            return Ok(DeltaFolderSyncResult {
                folder_index,
                mailbox,
                synced,
                deleted_provider_ids: Vec::new(),
                uid_validity_changed: true,
            });
        }

        let condstore_used =
            !qresync_used && capabilities.condstore && mailbox_info.highest_modseq.is_some();
        if condstore_used {
            if let Some(old_mailbox) = old_mailbox.as_ref() {
                if mailbox_info.uid_validity == old_mailbox.uid_validity
                    && old_mailbox
                        .highest_modseq
                        .zip(mailbox_info.highest_modseq)
                        .is_some_and(|(old_modseq, new_modseq)| new_modseq > old_modseq)
                {
                    let changed_since_query = Self::fetch_query_for_changed_since(
                        old_mailbox.highest_modseq.expect("checked is_some"),
                    );
                    session = self
                        .collect_synced_messages(
                            session,
                            &capabilities,
                            CollectSyncedMessages {
                                mailbox: &folder.name,
                                expected_uid_validity: mailbox.uid_validity,
                                uid_set: "1:*",
                                query: &changed_since_query,
                                min_uid: 1,
                                seen_uids: &mut seen_uids,
                                account_id: &self.account_id,
                                receiver: self.receiver,
                                synced: &mut synced,
                                min_failed_uid: &mut min_failed_uid,
                                retry: None,
                            },
                        )
                        .await?;
                }
            }
        }

        // UID-diff fallback for deletion detection. Only QRESYNC's VANISHED
        // reports expunges; CONDSTORE's CHANGEDSINCE returns changed/new
        // messages but NOT deletions. So every non-QRESYNC path (including
        // CONDSTORE-only servers like Dovecot, and the first delta after a
        if !qresync_used
            && mailbox_info.uid_validity
                == old_mailbox
                    .as_ref()
                    .map_or(mailbox_info.uid_validity, |c| c.uid_validity)
        {
            if let Some(old) = old_mailbox.as_ref() {
                if old.uid_next > 1 {
                    let server_uids: HashSet<u32> = session
                        .uid_search("ALL")
                        .await
                        .map_err(mxr_core::error::MxrError::from)?
                        .into_iter()
                        .collect();
                    for uid in 1..old.uid_next {
                        if !server_uids.contains(&uid) {
                            deleted_provider_ids
                                .push(folders::format_provider_id(&folder.name, uid));
                        }
                    }
                }
            }
        }

        let query = if mailbox_info.uid_next == 0 {
            // UIDNEXT unknown (server omitted it on SELECT). A stored/observed
            // 0 can never satisfy `new > old`, so trusting it wedges the folder
            (mailbox_info.exists > 0).then(|| "1:*".to_string())
        } else {
            match old_mailbox.as_ref() {
                Some(old_mailbox) if mailbox_info.uid_next > old_mailbox.uid_next => {
                    Some(format!("{}:*", old_mailbox.uid_next))
                }
                Some(_) => None,
                None if mailbox_info.exists == 0 => None,
                None => Some("1:*".to_string()),
            }
        };

        if let Some(query) = query {
            let min_uid = match old_mailbox.as_ref() {
                Some(old_mailbox)
                    if mailbox_info.uid_next != 0
                        && mailbox_info.uid_validity == old_mailbox.uid_validity =>
                {
                    old_mailbox.uid_next
                }
                _ => 1,
            };

            session = self
                .collect_synced_messages(
                    session,
                    &capabilities,
                    CollectSyncedMessages {
                        mailbox: &folder.name,
                        expected_uid_validity: mailbox.uid_validity,
                        uid_set: &query,
                        query: Self::imap_fetch_query(),
                        min_uid,
                        seen_uids: &mut seen_uids,
                        account_id: &self.account_id,
                        receiver: self.receiver,
                        synced: &mut synced,
                        min_failed_uid: &mut min_failed_uid,
                        retry: None,
                    },
                )
                .await?;
        }
        Self::floor_uid_next_to_failed(&mut mailbox, min_failed_uid);

        let _ = session.logout().await;
        Ok(DeltaFolderSyncResult {
            folder_index,
            mailbox,
            synced,
            deleted_provider_ids,
            uid_validity_changed: false,
        })
    }
}

#[async_trait]
impl MailSyncProvider for ImapProvider {
    fn name(&self) -> &str {
        "imap"
    }

    fn account_id(&self) -> &AccountId {
        &self.account_id
    }

    async fn server_certificate_sha256(&self) -> mxr_core::provider::Result<Option<String>> {
        transport::probe_server_certificate_sha256(&self.config)
            .await
            .map_err(mxr_core::error::MxrError::from)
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
                custom_keywords: true,
            },
            search: SearchCaps { server_side: false },
            push: PushCaps { streaming: true },
        }
    }

    fn describe_cursor(&self, cursor: &SyncCursor) -> String {
        match ImapCursor::decode(cursor) {
            Ok(None) => "initial".to_string(),
            Ok(Some(c)) => c.describe(),
            Err(_) => format!("expired len={}", cursor.as_bytes().len()),
        }
    }

    /// True for the `"v":"2"` generic backfill cursor and for the v1 Gmail All
    /// Mail backfill cursor. The engine then skips label re-sync, does not
    /// mark the fetched mail as live arrivals, and the daemon defers analytics
    /// and relationship work until the last page.
    fn is_backfill_cursor(&self, cursor: &SyncCursor) -> bool {
        ImapCursor::decode(cursor)
            .ok()
            .flatten()
            .is_some_and(|decoded| {
                decoded
                    .backfill()
                    .is_some_and(|backfill| backfill.gmail_all_mail)
                    || decoded.into_generic_backfill().is_some()
            })
    }

    /// Phase 3.1: open a dedicated IDLE watcher on a fresh
    /// authenticated session. Delegates to the session factory's
    /// `create_idle_watcher`, which checks the IDLE capability and
    /// returns `Ok(None)` for servers without it. The daemon's
    /// `idle_loop_for_account` then exits gracefully and the sync
    /// loop falls back to its periodic poll.
    async fn idle_watch(
        &self,
    ) -> mxr_core::provider::Result<Option<Box<dyn mxr_core::IdleWatcher>>> {
        self.session_factory
            .create_idle_watcher()
            .await
            .map_err(mxr_core::error::MxrError::from)
    }

    async fn authenticate(&mut self) -> mxr_core::provider::Result<()> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let _ = session.logout().await;
        Ok(())
    }

    async fn refresh_auth(&mut self) -> mxr_core::provider::Result<()> {
        Ok(())
    }

    async fn sync_labels(&self) -> mxr_core::provider::Result<Vec<Label>> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let folder_list = session
            .list_folders()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let _ = session.logout().await;

        Ok(folder_list
            .iter()
            .map(|f| {
                let mut label = if capabilities.x_gm_ext_1 {
                    folders::map_gmail_folder_to_label(
                        &f.name,
                        f.special_use.as_deref(),
                        &self.account_id,
                    )
                } else {
                    folders::map_folder_to_label(
                        &f.name,
                        f.special_use.as_deref(),
                        &self.account_id,
                    )
                };
                label.unread_count = f.unread_count.unwrap_or(0);
                label.total_count = f.total_count.unwrap_or(0);
                label
            })
            .collect())
    }

    async fn sync_messages(&self, cursor: &SyncCursor) -> mxr_core::provider::Result<SyncBatch> {
        match ImapCursor::decode(cursor)? {
            None => self.initial_sync().await,
            Some(decoded) => {
                if let Some(backfill) = decoded
                    .backfill()
                    .filter(|backfill| backfill.gmail_all_mail)
                    .cloned()
                {
                    return self.continue_gmail_backfill(&backfill).await;
                }
                if let Some(state) = decoded.clone().into_generic_backfill() {
                    return self.continue_generic_backfill(state).await;
                }
                let gmail = decoded.gmail_delta_state();
                let mailboxes = decoded.into_mailboxes();
                self.delta_sync(&mailboxes, gmail).await
            }
        }
    }

    async fn fetch_message(
        &self,
        provider_message_id: &str,
    ) -> mxr_core::provider::Result<Option<SyncedMessage>> {
        let (mailbox, uid) = folders::parse_provider_id(provider_message_id)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .select(&mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let fetched = session
            .uid_fetch(&uid.to_string(), Self::imap_fetch_query())
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let _ = session.logout().await;

        let Some(message) = fetched.first() else {
            return Ok(None);
        };

        match parse::imap_fetch_from_receiver(message, &mailbox, &self.account_id, self.receiver) {
            Ok(synced) => Ok(Some(synced)),
            Err(error) => Err(mxr_core::error::MxrError::Provider(error.to_string())),
        }
    }

    async fn fetch_attachment(
        &self,
        provider_message_id: &str,
        provider_attachment_id: &str,
    ) -> mxr_core::provider::Result<Vec<u8>> {
        let (mailbox, uid) = folders::parse_provider_id(provider_message_id)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .select(&mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        // BODY.PEEK[] (not BODY[]) so downloading an attachment does not
        // implicitly set \Seen and silently mark an unread message read.
        let fetched = session
            .uid_fetch(&uid.to_string(), "BODY.PEEK[]")
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let _ = session.logout().await;

        let msg = fetched.first().ok_or_else(|| {
            mxr_core::error::MxrError::Provider(format!("Message not found: {provider_message_id}"))
        })?;

        let raw = msg
            .body
            .as_ref()
            .ok_or_else(|| mxr_core::error::MxrError::Provider("Empty body".into()))?;

        let parsed = mail_parser::MessageParser::default().parse(raw);
        let parsed = parsed
            .ok_or_else(|| mxr_core::error::MxrError::Provider("Failed to parse message".into()))?;

        let part_idx: usize = provider_attachment_id.parse().map_err(|_| {
            mxr_core::error::MxrError::Provider(format!(
                "Invalid attachment ID: {provider_attachment_id}"
            ))
        })?;

        let part = parsed.root().parts().nth(part_idx).ok_or_else(|| {
            mxr_core::error::MxrError::Provider(format!("Attachment part {part_idx} not found"))
        })?;

        Ok(part.decoded().into_owned())
    }

    async fn apply_mutation(
        &self,
        _mutation_id: &str,
        mutation: &mxr_core::Mutation,
    ) -> mxr_core::provider::Result<()> {
        match mutation {
            mxr_core::Mutation::ModifyLabels {
                provider_message_id,
                add,
                remove,
            } => {
                self.apply_modify_labels(provider_message_id, add, remove)
                    .await
            }
            mxr_core::Mutation::Trash {
                provider_message_id,
            } => self.apply_trash(provider_message_id).await,
            mxr_core::Mutation::SetRead {
                provider_message_id,
                read,
            } => self.apply_set_read(provider_message_id, *read).await,
            mxr_core::Mutation::SetStarred {
                provider_message_id,
                starred,
            } => self.apply_set_starred(provider_message_id, *starred).await,
            mxr_core::Mutation::SetKeywords {
                provider_message_id,
                add,
                remove,
            } => {
                self.apply_set_keywords(provider_message_id, add, remove)
                    .await
            }
        }
    }

    async fn create_label(
        &self,
        name: &str,
        _color: Option<&str>,
    ) -> mxr_core::provider::Result<Label> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .create_mailbox(name)
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let _ = session.logout().await;

        Ok(folders::map_folder_to_label(name, None, &self.account_id))
    }

    async fn rename_label(
        &self,
        provider_label_id: &str,
        new_name: &str,
    ) -> mxr_core::provider::Result<Label> {
        self.assert_mutable_folder(provider_label_id).await?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .rename_mailbox(provider_label_id, new_name)
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let _ = session.logout().await;

        Ok(folders::map_folder_to_label(
            new_name,
            None,
            &self.account_id,
        ))
    }

    async fn delete_label(&self, provider_label_id: &str) -> mxr_core::provider::Result<()> {
        self.assert_mutable_folder(provider_label_id).await?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .delete_mailbox(provider_label_id)
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let _ = session.logout().await;
        Ok(())
    }

    async fn append_sent(
        &self,
        rfc822: &[u8],
        _internal_date: chrono::DateTime<chrono::Utc>,
    ) -> mxr_core::provider::Result<Option<String>> {
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let Some(sent_mailbox) = Self::resolve_sent_folder(&folders) else {
            warn!("no Sent folder on IMAP server; skipping APPEND of sent message");
            let _ = session.logout().await;
            return Ok(None);
        };

        let uid = session
            .uid_append(&sent_mailbox, &["\\Seen"], rfc822)
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let _ = session.logout().await;

        Ok(uid.map(|uid| folders::format_provider_id(&sent_mailbox, uid)))
    }
}

impl ImapProvider {
    async fn apply_modify_labels(
        &self,
        provider_message_id: &str,
        add: &[String],
        remove: &[String],
    ) -> mxr_core::provider::Result<()> {
        let (mailbox, uid) = folders::parse_provider_id(provider_message_id)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .select(&mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let uid_str = uid.to_string();

        let add_flags: Vec<&str> = add.iter().filter_map(|l| label_to_flag(l)).collect();
        let remove_flags: Vec<&str> = remove.iter().filter_map(|l| label_to_flag(l)).collect();

        if !add_flags.is_empty() {
            let flag_str = format!("+FLAGS ({})", add_flags.join(" "));
            session
                .uid_store(&uid_str, &flag_str)
                .await
                .map_err(mxr_core::error::MxrError::from)?;
        }

        if !remove_flags.is_empty() {
            let flag_str = format!("-FLAGS ({})", remove_flags.join(" "));
            session
                .uid_store(&uid_str, &flag_str)
                .await
                .map_err(mxr_core::error::MxrError::from)?;
        }

        let add_folders: Vec<String> = add
            .iter()
            .filter(|l| label_to_flag(l).is_none())
            .filter_map(|label| Self::resolve_folder_for_label(label, &folders))
            .filter(|folder| !folder.eq_ignore_ascii_case(&mailbox))
            .collect();

        let remove_current_mailbox = remove.iter().any(|label| {
            label.eq_ignore_ascii_case(&mailbox)
                || (mailbox.eq_ignore_ascii_case("INBOX") && label.eq_ignore_ascii_case("INBOX"))
        });

        if remove_current_mailbox && add_folders.is_empty() && mailbox.eq_ignore_ascii_case("INBOX")
        {
            let archive_folder =
                Self::resolve_folder_for_label("ARCHIVE", &folders).ok_or_else(|| {
                    mxr_core::error::MxrError::Provider(
                        "Archive folder not found on IMAP server".to_string(),
                    )
                })?;
            Self::move_selected_message(&mut *session, &uid_str, &archive_folder, &capabilities)
                .await?;
        } else if remove_current_mailbox && add_folders.len() == 1 {
            Self::move_selected_message(&mut *session, &uid_str, &add_folders[0], &capabilities)
                .await?;
        } else {
            for folder in &add_folders {
                session
                    .uid_copy(&uid_str, folder)
                    .await
                    .map_err(mxr_core::error::MxrError::from)?;
            }

            if remove_current_mailbox {
                Self::delete_selected_message(&mut *session, &uid_str, &capabilities).await?;
            }
        }

        let _ = session.logout().await;
        Ok(())
    }

    async fn apply_trash(&self, provider_message_id: &str) -> mxr_core::provider::Result<()> {
        let (mailbox, uid) = folders::parse_provider_id(provider_message_id)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .select(&mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::error::MxrError::from)?;
        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let uid_str = uid.to_string();
        let trash_folder = Self::resolve_folder_for_label("TRASH", &folders)
            .unwrap_or_else(|| self.trash_folder.clone());

        if mailbox.eq_ignore_ascii_case(&trash_folder) {
            let _ = session.logout().await;
            return Ok(());
        }

        Self::move_selected_message(&mut *session, &uid_str, &trash_folder, &capabilities).await?;

        let _ = session.logout().await;

        debug!(
            provider_id = provider_message_id,
            trash_folder = %trash_folder,
            "IMAP trash complete"
        );

        Ok(())
    }

    async fn apply_set_read(
        &self,
        provider_message_id: &str,
        read: bool,
    ) -> mxr_core::provider::Result<()> {
        let (mailbox, uid) = folders::parse_provider_id(provider_message_id)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .select(&mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let flag_op = if read {
            "+FLAGS (\\Seen)"
        } else {
            "-FLAGS (\\Seen)"
        };

        session
            .uid_store(&uid.to_string(), flag_op)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let _ = session.logout().await;
        Ok(())
    }

    async fn apply_set_starred(
        &self,
        provider_message_id: &str,
        starred: bool,
    ) -> mxr_core::provider::Result<()> {
        let (mailbox, uid) = folders::parse_provider_id(provider_message_id)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .select(&mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let flag_op = if starred {
            "+FLAGS (\\Flagged)"
        } else {
            "-FLAGS (\\Flagged)"
        };

        session
            .uid_store(&uid.to_string(), flag_op)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let _ = session.logout().await;
        Ok(())
    }

    /// Emit `UID STORE +FLAGS (...)` and `-FLAGS (...)` for the supplied
    /// keyword adds and removes. RFC 3501 allows custom atoms as flags
    /// alongside the `\System` flags; keywords are passed through
    /// verbatim (case-sensitive, no normalisation).
    async fn apply_set_keywords(
        &self,
        provider_message_id: &str,
        add: &[String],
        remove: &[String],
    ) -> mxr_core::provider::Result<()> {
        // Keyword atoms are interpolated verbatim into `+FLAGS (...)` /
        // `-FLAGS (...)` and handed to `uid_store`, which does NOT validate
        // them. A crafted keyword (e.g. `x) (\Deleted` or one containing CRLF)
        for keyword in add.iter().chain(remove.iter()) {
            if !is_valid_imap_keyword(keyword) {
                return Err(mxr_core::error::MxrError::Provider(format!(
                    "Refusing unsafe IMAP keyword {keyword:?}: keyword atoms must not contain \
                     whitespace, control characters, or any of ()%*\\{{\""
                )));
            }
        }

        let (mailbox, uid) = folders::parse_provider_id(provider_message_id)
            .map_err(mxr_core::error::MxrError::from)?;

        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        session
            .select(&mailbox)
            .await
            .map_err(mxr_core::error::MxrError::from)?;

        let uid_str = uid.to_string();
        if !add.is_empty() {
            let flag_str = format!("+FLAGS ({})", add.join(" "));
            session
                .uid_store(&uid_str, &flag_str)
                .await
                .map_err(mxr_core::error::MxrError::from)?;
        }
        if !remove.is_empty() {
            let flag_str = format!("-FLAGS ({})", remove.join(" "));
            session
                .uid_store(&uid_str, &flag_str)
                .await
                .map_err(mxr_core::error::MxrError::from)?;
        }

        let _ = session.logout().await;
        Ok(())
    }
}

/// Map known label names to IMAP flags. Returns None for folder-based labels.
///
/// Every value returned here is a fixed, known-safe system-flag constant, so
/// the `+FLAGS`/`-FLAGS` builders in `apply_modify_labels` that consume it are
/// injection-safe. Only free-form custom keywords (`apply_set_keywords`) need
/// the `is_valid_imap_keyword` guard.
fn label_to_flag(label: &str) -> Option<&'static str> {
    match label.to_uppercase().as_str() {
        "READ" | "SEEN" => Some("\\Seen"),
        "STARRED" | "FLAGGED" => Some("\\Flagged"),
        "DRAFT" | "DRAFTS" => Some("\\Draft"),
        "ANSWERED" => Some("\\Answered"),
        "DELETED" | "TRASH" => Some("\\Deleted"),
        _ => None,
    }
}

/// Whether a string is a safe RFC 3501 flag-keyword atom to interpolate into a
/// `UID STORE +FLAGS (...)` argument. Rejects empty atoms and anything with
/// whitespace, control characters, or the IMAP atom-special / quoting chars
/// `()%*\{"` — the vectors a crafted keyword would use to inject extra command
/// tokens or CRLF into the store command.
fn is_valid_imap_keyword(atom: &str) -> bool {
    !atom.is_empty()
        && !atom.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '(' | ')' | '%' | '*' | '\\' | '{' | '"')
        })
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "IMAP tests unwrap fixture setup for direct failures"
    )]

    use super::*;
    use crate::session::mock::MockImapSessionFactory;
    use crate::types::*;

    #[tokio::test]
    async fn original_google_bytes_verify_but_gmail_extensions_do_not_change_endpoint_trust() {
        use mxr_mail_parse::receiver_arc::{
            test_fixtures::{fixture, SIGNED},
            ReceiverVerifier,
        };
        for host in ["imap.gmail.com", "compatible.example"] {
            let (raw, dns) = fixture("google.com", "stripe.com", &SIGNED, false).await;
            let config = ImapConfig::new(
                host.into(),
                993,
                "test@example.com".into(),
                "synthetic".into(),
                true,
                true,
            );
            let mut provider = ImapProvider::new(AccountId::new(), config);
            provider.receiver_verifier = ReceiverVerifier::for_test(dns);
            let mut fetched = make_fetched_message(7, "fixture", "notifications@stripe.com");
            fetched.body = Some(raw.into_bytes());
            fetched.internal_date = Some(chrono::DateTime::UNIX_EPOCH);
            fetched.gmail_msg_id = Some(123);
            let (mut seen, mut synced, mut failed) = (HashSet::new(), Vec::new(), None);
            let mut request = CollectSyncedMessages {
                mailbox: "INBOX",
                expected_uid_validity: 1,
                uid_set: "7",
                query: "BODY.PEEK[]",
                min_uid: 1,
                seen_uids: &mut seen,
                account_id: &provider.account_id,
                receiver: provider.receiver,
                synced: &mut synced,
                min_failed_uid: &mut failed,
                retry: None,
            };
            provider
                .append_fetched_messages(&[fetched], &mut request)
                .await;
            assert_eq!(synced.len(), 1);
            if host == "imap.gmail.com" {
                assert!(
                    matches!(&synced[0].arrival.sender, mxr_core::SenderCheck::Verified { host } if host == "stripe.com")
                );
                assert!(
                    synced[0]
                        .arrival
                        .received_at
                        .expect("signed handling time")
                        .timestamp()
                        > 0
                );
            } else {
                assert!(matches!(
                    synced[0].arrival.sender,
                    mxr_core::SenderCheck::Unverified {
                        reason: mxr_core::UnverifiedReason::ImapGivesNoVerdict
                    }
                ));
                assert!(synced[0].arrival.message_fingerprint.is_none());
            }
        }
    }

    fn test_config() -> ImapConfig {
        ImapConfig::new(
            "imap.test.com".to_string(),
            993,
            "test@test.com".to_string(),
            "test/imap".to_string(),
            true,
            true,
        )
    }

    fn make_fetched_message(uid: u32, subject: &str, from_email: &str) -> FetchedMessage {
        let raw = format!(
            "From: {from_email}\r\nTo: me@test.com\r\nSubject: {subject}\r\nDate: Mon, 1 Jan 2024 12:00:00 +0000\r\nMessage-ID: <msg{uid}@test.com>\r\nContent-Type: text/plain\r\n\r\nBody of {subject}"
        );
        FetchedMessage {
            uid,
            flags: vec!["\\Seen".to_string()],
            envelope: None,
            body: Some(raw.into_bytes()),
            header: None,
            size: Some(1024),
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        }
    }

    fn mailbox_info(uid_validity: u32, uid_next: u32, exists: u32) -> MailboxInfo {
        MailboxInfo {
            uid_validity,
            uid_next,
            exists,
            highest_modseq: None,
        }
    }

    fn folder_info(name: &str, special_use: Option<&str>) -> FolderInfo {
        FolderInfo {
            name: name.to_string(),
            special_use: special_use.map(str::to_string),
            ..Default::default()
        }
    }

    fn imap_cursor(uid_validity: u32, uid_next: u32) -> SyncCursor {
        ImapCursor::new(
            vec![ImapMailboxCursor {
                mailbox: "INBOX".into(),
                uid_validity,
                uid_next,
                highest_modseq: None,
            }],
            None,
        )
        .encode()
    }

    fn imap_cursor_mailboxes(mailboxes: Vec<ImapMailboxCursor>) -> SyncCursor {
        ImapCursor::new(mailboxes, None).encode()
    }

    fn decoded_imap_inbox(cursor: &SyncCursor) -> ImapMailboxCursor {
        crate::cursor::ImapCursor::decode(cursor)
            .expect("test cursor must decode")
            .expect("test cursor must not be Initial")
            .into_mailboxes()
            .into_iter()
            .find(|m| m.mailbox.eq_ignore_ascii_case("INBOX"))
            .expect("INBOX entry missing")
    }

    fn decoded_imap_mailboxes(cursor: &SyncCursor) -> Vec<ImapMailboxCursor> {
        crate::cursor::ImapCursor::decode(cursor)
            .expect("test cursor must decode")
            .expect("test cursor must not be Initial")
            .into_mailboxes()
    }

    #[tokio::test]
    async fn sync_labels_returns_mapped_folders() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 1, 0),
            vec![],
            vec![
                folder_info("INBOX", Some("\\Inbox")),
                folder_info("Sent Messages", Some("\\Sent")),
                folder_info("Drafts", Some("\\Drafts")),
                folder_info("Projects/Work", None),
            ],
        );

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let labels = provider.sync_labels().await.unwrap();
        assert_eq!(labels.len(), 4);
        assert_eq!(labels[0].name, "INBOX");
        assert_eq!(labels[0].kind, LabelKind::System);
        assert_eq!(labels[1].name, "SENT");
        assert_eq!(labels[1].kind, LabelKind::System);
        assert_eq!(labels[3].name, "Projects/Work");
        assert_eq!(labels[3].kind, LabelKind::Folder);
    }

    #[tokio::test]
    async fn initial_sync_isolates_malformed_fetch_literals() {
        let good_before = make_fetched_message(1, "Before malformed", "alice@example.com");
        let good_after = make_fetched_message(3, "After malformed", "carol@example.com");
        let factory = MockImapSessionFactory::new(mailbox_info(1, 4, 3), vec![], vec![])
            .with_mailbox_fetch_results(
                "INBOX",
                vec![1, 2, 3],
                vec![
                    Err(error::ImapProviderError::MalformedFetchResponse),
                    Ok(vec![good_before]),
                    Err(error::ImapProviderError::MalformedFetchResponse),
                    Ok(vec![good_after]),
                ],
            );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider.sync_messages(&SyncCursor::empty()).await.unwrap();

        assert_eq!(
            batch
                .upserted
                .iter()
                .map(|message| message.envelope.provider_id.as_str())
                .collect::<Vec<_>>(),
            vec!["INBOX:1", "INBOX:3"]
        );
        assert_eq!(decoded_imap_inbox(&batch.next_cursor).uid_next, 4);

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands
            .iter()
            .any(|command| command.contains("UID FETCH 3,2,1 ")));
        assert!(commands
            .iter()
            .any(|command| command.contains("UID FETCH 2 ")));
        assert_eq!(
            commands
                .iter()
                .filter(|command| command.as_str() == "SELECT INBOX")
                .count(),
            3,
            "the failed batch and malformed UID must each be followed by a fresh session"
        );
    }

    #[tokio::test]
    async fn initial_sync_fetches_multiple_mailboxes_and_skips_all_mail() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 2, 1),
            vec![
                vec![make_fetched_message(
                    1,
                    "Inbox message",
                    "alice@example.com",
                )],
                vec![make_fetched_message(
                    1,
                    "Archive message",
                    "bob@example.com",
                )],
            ],
            vec![
                folder_info("INBOX", Some("\\Inbox")),
                folder_info("Archive", Some("\\Archive")),
                folder_info("All Mail", Some("\\All")),
            ],
        );

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider.sync_messages(&SyncCursor::empty()).await.unwrap();
        assert_eq!(batch.upserted.len(), 2);
        assert_eq!(batch.upserted[0].envelope.provider_id, "INBOX:1");
        assert_eq!(batch.upserted[1].envelope.provider_id, "Archive:1");
        let mailboxes = decoded_imap_mailboxes(&batch.next_cursor);
        assert_eq!(mailboxes.len(), 2);
        assert!(mailboxes.iter().any(|mailbox| mailbox.mailbox == "INBOX"));
        assert!(mailboxes.iter().any(|mailbox| mailbox.mailbox == "Archive"));
    }

    #[tokio::test]
    async fn gmail_initial_sync_uses_all_mail_and_x_gm_labels() {
        let mut inbox_copy = make_fetched_message(1, "Inbox copy", "alice@example.com");
        inbox_copy.gmail_labels = vec!["\\Inbox".into(), "Work".into(), "\\Starred".into()];
        let mut archived_only = make_fetched_message(2, "Archived only", "bob@example.com");
        archived_only.gmail_labels = vec!["Work".into()];

        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 3, 2),
            vec![],
            vec![
                folder_info("INBOX", Some("\\Inbox")),
                folder_info("Sent Mail", Some("\\Sent")),
                folder_info("All Mail", Some("\\All")),
            ],
        )
        .with_capabilities(ImapCapabilities {
            x_gm_ext_1: true,
            ..Default::default()
        })
        .with_mailbox_fetches("All Mail", vec![vec![inbox_copy, archived_only]]);
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider.sync_messages(&SyncCursor::empty()).await.unwrap();

        assert_eq!(batch.upserted.len(), 2);
        assert_eq!(batch.upserted[0].envelope.provider_id, "All Mail:1");
        assert_eq!(
            batch.upserted[0].envelope.label_provider_ids,
            vec!["INBOX", "Work", "STARRED"]
        );
        assert_eq!(batch.upserted[1].envelope.provider_id, "All Mail:2");
        assert_eq!(batch.upserted[1].envelope.label_provider_ids, vec!["Work"]);
        assert!(!batch.has_more);

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.contains(&"SELECT All Mail".to_string()));
        assert!(commands
            .iter()
            .any(|command| command.contains("X-GM-LABELS")));
        assert!(!commands.contains(&"SELECT INBOX".to_string()));
        assert!(!commands.contains(&"SELECT Sent Mail".to_string()));
    }

    #[tokio::test]
    async fn gmail_initial_sync_is_paginated_and_resumable() {
        let first_page = make_fetched_message(1, "First page", "alice@example.com");
        let second_page = make_fetched_message(501, "Second page", "bob@example.com");
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 502, 501),
            vec![],
            vec![folder_info("All Mail", Some("\\All"))],
        )
        .with_capabilities(ImapCapabilities {
            x_gm_ext_1: true,
            ..Default::default()
        })
        .with_mailbox_fetches("All Mail", vec![vec![first_page], vec![second_page]]);
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let first = provider.sync_messages(&SyncCursor::empty()).await.unwrap();
        assert_eq!(first.upserted.len(), 1);
        assert!(first.has_more);

        let second = provider.sync_messages(&first.next_cursor).await.unwrap();
        assert_eq!(second.upserted.len(), 1);
        assert_eq!(second.upserted[0].envelope.provider_id, "All Mail:501");
        assert!(!second.has_more);
        let mailboxes = decoded_imap_mailboxes(&second.next_cursor);
        assert_eq!(mailboxes[0].uid_next, 502);

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.iter().any(|command| {
            command.contains("UID FETCH 1:500") && command.contains("X-GM-LABELS")
        }));
        assert!(commands.iter().any(|command| {
            command.contains("UID FETCH 501:501") && command.contains("X-GM-LABELS")
        }));
    }

    fn gmail_all_mail_cursor(uid_next: u32, highest_modseq: u64) -> SyncCursor {
        imap_cursor_mailboxes(vec![ImapMailboxCursor {
            mailbox: "All Mail".into(),
            uid_validity: 1,
            uid_next,
            highest_modseq: Some(highest_modseq),
        }])
    }

    fn gmail_condstore_factory(
        uid_next: u32,
        highest_modseq: u64,
        fetches: Vec<Vec<FetchedMessage>>,
    ) -> MockImapSessionFactory {
        MockImapSessionFactory::new(
            MailboxInfo {
                uid_validity: 1,
                uid_next,
                exists: uid_next - 1,
                highest_modseq: Some(highest_modseq),
            },
            vec![],
            vec![
                folder_info("INBOX", Some("\\Inbox")),
                folder_info("All Mail", Some("\\All")),
            ],
        )
        .with_capabilities(ImapCapabilities {
            x_gm_ext_1: true,
            condstore: true,
            ..Default::default()
        })
        .with_mailbox_fetches("All Mail", fetches)
    }

    #[tokio::test]
    async fn gmail_delta_refetches_stored_mail_whose_flags_or_labels_changed() {
        let mut read_and_archived = make_fetched_message(1, "Read, archived", "alice@example.com");
        read_and_archived.gmail_labels = vec!["Work".into()];
        let mut back_in_inbox = make_fetched_message(2, "Back in inbox", "bob@example.com");
        back_in_inbox.flags = vec![];
        back_in_inbox.gmail_labels = vec!["\\Inbox".into()];
        let mut new_mail = make_fetched_message(3, "New", "carol@example.com");
        new_mail.gmail_labels = vec!["\\Inbox".into()];
        let factory = gmail_condstore_factory(
            4,
            12,
            vec![
                vec![uid_only(1), uid_only(2)],
                vec![read_and_archived, back_in_inbox],
                vec![new_mail],
            ],
        );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider
            .sync_messages(&gmail_all_mail_cursor(3, 10))
            .await
            .unwrap();

        let commands = log.lock().unwrap().commands.clone();
        let query = ImapProvider::gmail_fetch_query();
        let fetches: Vec<_> = commands
            .iter()
            .filter(|command| command.starts_with("UID FETCH"))
            .cloned()
            .collect();
        assert_eq!(
            fetches,
            vec![
                "UID FETCH 1:2 (UID) (CHANGEDSINCE 10)".to_string(),
                format!("UID FETCH 1:2 {query}"),
                format!("UID FETCH 3:* {query}"),
            ]
        );
        let stored: Vec<_> = batch
            .upserted
            .iter()
            .map(|message| {
                (
                    message.envelope.provider_id.as_str(),
                    message
                        .envelope
                        .flags
                        .contains(mxr_core::MessageFlags::READ),
                    message.envelope.label_provider_ids.clone(),
                )
            })
            .collect();
        assert_eq!(
            stored,
            vec![
                ("All Mail:1", true, vec!["Work".to_string()]),
                ("All Mail:2", false, vec!["INBOX".to_string()]),
                ("All Mail:3", true, vec!["INBOX".to_string()]),
            ]
        );
        let mailboxes = decoded_imap_mailboxes(&batch.next_cursor);
        assert_eq!(mailboxes[0].uid_next, 4);
        assert_eq!(mailboxes[0].highest_modseq, Some(12));
    }

    #[tokio::test]
    async fn gmail_delta_fetches_nothing_when_modseq_has_not_moved() {
        let factory = gmail_condstore_factory(3, 10, vec![]);
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider
            .sync_messages(&gmail_all_mail_cursor(3, 10))
            .await
            .unwrap();

        assert!(batch.upserted.is_empty());
        let commands = log.lock().unwrap().commands.clone();
        assert!(
            !commands
                .iter()
                .any(|command| command.starts_with("UID FETCH")),
            "{commands:?}"
        );
    }

    fn uid_only(uid: u32) -> FetchedMessage {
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

    fn gmail_state(cursor: &SyncCursor) -> (Option<u64>, Option<GmailChangesCursor>, Vec<u32>) {
        let decoded = ImapCursor::decode(cursor).unwrap().unwrap();
        let GmailDeltaState {
            changes,
            retry_uids,
            ..
        } = decoded.gmail_delta_state();
        let modseq = decoded.into_mailboxes()[0].highest_modseq;
        (modseq, changes, retry_uids)
    }

    #[tokio::test]
    async fn gmail_delta_pages_changed_mail_and_saves_the_modseq_once_done() {
        let page = GMAIL_CHANGES_PAGE_MESSAGES as u32;
        let last = page + 1;
        let factory = gmail_condstore_factory(
            last + 1,
            12,
            vec![
                (1..=last).map(uid_only).collect(),
                vec![make_fetched_message(1, "First", "alice@example.com")],
                vec![uid_only(last)],
                vec![make_fetched_message(last, "Last", "bob@example.com")],
            ],
        );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let first = provider
            .sync_messages(&gmail_all_mail_cursor(last + 1, 10))
            .await
            .unwrap();
        assert!(first.has_more);
        let walk = GmailChangesCursor {
            since: 10,
            until: 12,
            next_uid: last,
            end_uid: last,
        };
        assert_eq!(
            gmail_state(&first.next_cursor),
            (Some(10), Some(walk), vec![])
        );

        let second = provider.sync_messages(&first.next_cursor).await.unwrap();
        assert!(!second.has_more);
        assert_eq!(second.upserted.len(), 1);
        assert_eq!(gmail_state(&second.next_cursor), (Some(12), None, vec![]));

        let query = ImapProvider::gmail_fetch_query();
        let fetches: Vec<_> = log
            .lock()
            .unwrap()
            .commands
            .iter()
            .filter(|command| command.starts_with("UID FETCH"))
            .cloned()
            .collect();
        assert_eq!(
            fetches,
            vec![
                format!("UID FETCH 1:{last} (UID) (CHANGEDSINCE 10)"),
                format!("UID FETCH 1:{page} {query}"),
                format!("UID FETCH {last}:{last} (UID) (CHANGEDSINCE 10)"),
                format!("UID FETCH {last} {query}"),
            ]
        );
    }

    #[tokio::test]
    async fn gmail_delta_fetches_changed_mail_that_failed_to_parse_again() {
        let factory = gmail_condstore_factory(
            4,
            12,
            vec![
                vec![uid_only(1), uid_only(3)],
                vec![
                    make_fetched_message(1, "Parses", "alice@example.com"),
                    uid_only(3),
                ],
                vec![make_fetched_message(3, "Parses now", "bob@example.com")],
            ],
        );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let first = provider
            .sync_messages(&gmail_all_mail_cursor(4, 10))
            .await
            .unwrap();
        assert_eq!(first.upserted.len(), 1);
        assert_eq!(gmail_state(&first.next_cursor), (Some(12), None, vec![3]));

        let second = provider.sync_messages(&first.next_cursor).await.unwrap();
        assert_eq!(second.upserted.len(), 1);
        assert_eq!(second.upserted[0].envelope.provider_id, "All Mail:3");
        assert_eq!(gmail_state(&second.next_cursor), (Some(12), None, vec![]));
        let query = ImapProvider::gmail_fetch_query();
        assert!(log
            .lock()
            .unwrap()
            .commands
            .contains(&format!("UID FETCH 3 {query}")));
    }

    #[tokio::test]
    async fn gmail_delta_fetches_a_retried_uid_once_when_it_changed_again() {
        let factory = gmail_condstore_factory(
            3,
            12,
            vec![
                vec![make_fetched_message(2, "Retried", "bob@example.com")],
                vec![uid_only(1), uid_only(2)],
                vec![
                    make_fetched_message(1, "Changed", "alice@example.com"),
                    make_fetched_message(2, "Retried", "bob@example.com"),
                ],
            ],
        );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));
        let cursor = ImapCursor::new_gmail_delta(
            ImapMailboxCursor {
                mailbox: "All Mail".into(),
                uid_validity: 1,
                uid_next: 3,
                highest_modseq: Some(10),
            },
            None,
            None,
            vec![2],
            None,
        )
        .encode();

        let batch = provider.sync_messages(&cursor).await.unwrap();

        let stored: Vec<_> = batch
            .upserted
            .iter()
            .map(|message| message.envelope.provider_id.as_str())
            .collect();
        assert_eq!(stored, vec!["All Mail:2", "All Mail:1"]);
        let query = ImapProvider::gmail_fetch_query();
        let fetches: Vec<_> = log
            .lock()
            .unwrap()
            .commands
            .iter()
            .filter(|command| command.starts_with("UID FETCH"))
            .cloned()
            .collect();
        assert_eq!(
            fetches,
            vec![
                format!("UID FETCH 2 {query}"),
                "UID FETCH 1:2 (UID) (CHANGEDSINCE 10)".to_string(),
                format!("UID FETCH 1 {query}"),
            ]
        );
    }

    fn gmail_retry_cursor(uid_next: u32, retry_uids: Vec<u32>) -> SyncCursor {
        ImapCursor::new_gmail_delta(
            ImapMailboxCursor {
                mailbox: "All Mail".into(),
                uid_validity: 1,
                uid_next,
                highest_modseq: Some(10),
            },
            None,
            None,
            retry_uids,
            None,
        )
        .encode()
    }

    #[tokio::test]
    async fn gmail_delta_keeps_a_retried_uid_whose_fetch_stays_malformed() {
        let factory = gmail_condstore_factory(4, 10, vec![]).with_mailbox_fetch_results(
            "All Mail",
            vec![],
            vec![
                Err(error::ImapProviderError::MalformedFetchResponse),
                Err(error::ImapProviderError::MalformedFetchResponse),
            ],
        );
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider
            .sync_messages(&gmail_retry_cursor(4, vec![3]))
            .await
            .unwrap();

        assert!(batch.upserted.is_empty());
        assert_eq!(gmail_state(&batch.next_cursor), (Some(10), None, vec![3]));
    }

    #[tokio::test]
    async fn gmail_delta_fetches_a_malformed_retry_once_when_it_changed_again() {
        let factory = gmail_condstore_factory(3, 12, vec![]).with_mailbox_fetch_results(
            "All Mail",
            vec![],
            vec![
                Err(error::ImapProviderError::MalformedFetchResponse),
                Err(error::ImapProviderError::MalformedFetchResponse),
                Ok(vec![uid_only(1), uid_only(2)]),
                Ok(vec![make_fetched_message(
                    1,
                    "Changed",
                    "alice@example.com",
                )]),
            ],
        );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider
            .sync_messages(&gmail_retry_cursor(3, vec![2]))
            .await
            .unwrap();

        let stored: Vec<_> = batch
            .upserted
            .iter()
            .map(|message| message.envelope.provider_id.as_str())
            .collect();
        assert_eq!(stored, vec!["All Mail:1"]);
        assert_eq!(gmail_state(&batch.next_cursor), (Some(12), None, vec![2]));
        let query = ImapProvider::gmail_fetch_query();
        let fetches: Vec<_> = log
            .lock()
            .unwrap()
            .commands
            .iter()
            .filter(|command| command.starts_with("UID FETCH"))
            .cloned()
            .collect();
        assert_eq!(
            fetches,
            vec![
                format!("UID FETCH 2 {query}"),
                format!("UID FETCH 2 {query}"),
                "UID FETCH 1:2 (UID) (CHANGEDSINCE 10)".to_string(),
                format!("UID FETCH 1 {query}"),
            ]
        );
    }

    #[tokio::test]
    async fn gmail_delta_retries_uids_past_the_first_page_before_failures_again() {
        let page = GMAIL_CHANGES_PAGE_MESSAGES as u32;
        let last = page + 1;
        let factory = gmail_condstore_factory(
            last + 1,
            10,
            vec![
                (1..=page).map(uid_only).collect(),
                std::iter::once(make_fetched_message(last, "Parses now", "bob@example.com"))
                    .chain((1..page).map(uid_only))
                    .collect(),
            ],
        );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let first = provider
            .sync_messages(&gmail_retry_cursor(last + 1, (1..=last).collect()))
            .await
            .unwrap();
        assert!(first.upserted.is_empty());
        let queue: Vec<u32> = std::iter::once(last).chain(1..=page).collect();
        assert_eq!(gmail_state(&first.next_cursor), (Some(10), None, queue));

        let second = provider.sync_messages(&first.next_cursor).await.unwrap();
        assert_eq!(second.upserted.len(), 1);
        assert_eq!(
            second.upserted[0].envelope.provider_id,
            format!("All Mail:{last}")
        );
        let queue: Vec<u32> = std::iter::once(page).chain(1..page).collect();
        assert_eq!(gmail_state(&second.next_cursor), (Some(10), None, queue));
        let query = ImapProvider::gmail_fetch_query();
        let fetches: Vec<_> = log
            .lock()
            .unwrap()
            .commands
            .iter()
            .filter(|command| command.starts_with("UID FETCH"))
            .cloned()
            .collect();
        assert_eq!(
            fetches,
            vec![
                format!("UID FETCH 1:{page} {query}"),
                format!("UID FETCH 1:{},{last} {query}", page - 1),
            ]
        );
    }

    fn all_mail_saved_at(highest_modseq: Option<u64>) -> (ImapMailboxCursor, MailboxInfo) {
        (
            ImapMailboxCursor {
                mailbox: "All Mail".into(),
                uid_validity: 1,
                uid_next: 3,
                highest_modseq,
            },
            MailboxInfo {
                uid_validity: 1,
                uid_next: 3,
                exists: 2,
                highest_modseq: Some(12),
            },
        )
    }

    #[test]
    fn gmail_asks_for_no_changes_without_condstore() {
        let (saved, now) = all_mail_saved_at(Some(10));
        let no_condstore = ImapCapabilities::default();
        assert_eq!(
            ImapProvider::gmail_changed_since(&saved, &now, &no_condstore),
            None
        );
    }

    #[test]
    fn gmail_asks_for_no_changes_without_a_saved_modseq() {
        let (saved, now) = all_mail_saved_at(None);
        let condstore = ImapCapabilities {
            condstore: true,
            ..Default::default()
        };
        assert_eq!(
            ImapProvider::gmail_changed_since(&saved, &now, &condstore),
            None
        );
    }

    fn gmail_all_mail_after_deletes(
        uid_next: u32,
        exists: u32,
        listed: Vec<u32>,
    ) -> MockImapSessionFactory {
        MockImapSessionFactory::new(
            mailbox_info(1, uid_next, exists),
            vec![],
            vec![folder_info("All Mail", Some("\\All"))],
        )
        .with_capabilities(ImapCapabilities {
            x_gm_ext_1: true,
            ..Default::default()
        })
        .with_uid_search("All Mail", listed)
    }

    async fn gmail_delta_removals(uid_next: u32, factory: MockImapSessionFactory) -> Vec<String> {
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));
        let cursor = imap_cursor_mailboxes(vec![ImapMailboxCursor {
            mailbox: "All Mail".into(),
            uid_validity: 1,
            uid_next,
            highest_modseq: None,
        }]);
        provider
            .sync_messages(&cursor)
            .await
            .unwrap()
            .deleted_provider_ids
    }

    #[tokio::test]
    async fn gmail_delta_removes_stored_mail_that_left_all_mail() {
        let removed =
            gmail_delta_removals(6, gmail_all_mail_after_deletes(6, 3, vec![1, 3, 5])).await;
        assert_eq!(removed, vec!["All Mail:2", "All Mail:4"]);
    }

    /// Gmail's IMAP folder size limit lists only the newest messages. The
    /// stored mail below them is still in Gmail.
    #[tokio::test]
    async fn gmail_delta_keeps_stored_mail_below_a_limited_window() {
        let removed =
            gmail_delta_removals(10, gmail_all_mail_after_deletes(10, 3, vec![7, 8, 9])).await;
        assert!(removed.is_empty(), "{removed:?}");
    }

    #[tokio::test]
    async fn gmail_delta_removes_a_gap_inside_a_limited_window() {
        let removed =
            gmail_delta_removals(10, gmail_all_mail_after_deletes(10, 2, vec![7, 9])).await;
        assert_eq!(removed, vec!["All Mail:8"]);
    }

    /// UID 2 changed, was fetched, then left All Mail before the search, while
    /// UID 4 arrived. The answer still lists as many as SELECT's EXISTS.
    #[tokio::test]
    async fn gmail_delta_leaves_mail_that_left_all_mail_out_of_the_upserts() {
        let factory = gmail_condstore_factory(4, 12, vec![]).with_mailbox_fetch_results(
            "All Mail",
            vec![1, 3, 4],
            vec![
                Ok(vec![uid_only(2)]),
                Ok(vec![make_fetched_message(2, "Trashed", "bob@example.com")]),
            ],
        );
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider
            .sync_messages(&gmail_retry_cursor(4, vec![]))
            .await
            .unwrap();

        assert_eq!(batch.deleted_provider_ids, vec!["All Mail:2"]);
        let stored: Vec<_> = batch
            .upserted
            .iter()
            .map(|message| message.envelope.provider_id.as_str())
            .collect();
        assert!(stored.is_empty(), "{stored:?}");
    }

    /// A delta whose last search listed UIDs 1, 3 and 5 below UIDNEXT 6.
    fn gmail_cursor_after_a_search(uid_next: u32) -> SyncCursor {
        ImapCursor::new_gmail_delta(
            ImapMailboxCursor {
                mailbox: "All Mail".into(),
                uid_validity: 1,
                uid_next,
                highest_modseq: None,
            },
            None,
            None,
            vec![],
            Some(LISTED_1_3_5),
        )
        .encode()
    }

    const LISTED_1_3_5: GmailListedCursor = GmailListedCursor {
        lowest: 1,
        below: 6,
        count: 3,
    };

    fn gmail_listed(cursor: &SyncCursor) -> Option<GmailListedCursor> {
        ImapCursor::decode(cursor)
            .unwrap()
            .unwrap()
            .gmail_delta_state()
            .listed
    }

    /// UIDs 6 and 7 arrived after that search, and 6 has left. 1, 3 and 5 are
    /// all still listed, so the gaps at 2 and 4 are not listed as removed again.
    #[tokio::test]
    async fn gmail_delta_diffs_only_new_uids_while_searched_mail_stays() {
        let provider = ImapProvider::with_session_factory(
            AccountId::new(),
            test_config(),
            Box::new(gmail_all_mail_after_deletes(8, 4, vec![1, 3, 5, 7])),
        );

        let batch = provider
            .sync_messages(&gmail_cursor_after_a_search(8))
            .await
            .unwrap();

        assert_eq!(batch.deleted_provider_ids, vec!["All Mail:6"]);
        assert_eq!(
            gmail_listed(&batch.next_cursor),
            Some(GmailListedCursor {
                lowest: 1,
                below: 8,
                count: 4,
            })
        );
    }

    #[tokio::test]
    async fn gmail_delta_diffs_every_gap_once_searched_mail_left() {
        let provider = ImapProvider::with_session_factory(
            AccountId::new(),
            test_config(),
            Box::new(gmail_all_mail_after_deletes(8, 3, vec![1, 5, 7])),
        );

        let batch = provider
            .sync_messages(&gmail_cursor_after_a_search(8))
            .await
            .unwrap();

        assert_eq!(
            batch.deleted_provider_ids,
            vec!["All Mail:2", "All Mail:3", "All Mail:4", "All Mail:6"]
        );
    }

    #[tokio::test]
    async fn gmail_delta_keeps_the_last_search_when_the_search_fails() {
        let factory =
            gmail_all_mail_after_deletes(8, 4, vec![1, 3, 5, 7]).with_failing_uid_search();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider
            .sync_messages(&gmail_cursor_after_a_search(8))
            .await
            .unwrap();

        assert!(batch.deleted_provider_ids.is_empty());
        assert_eq!(gmail_listed(&batch.next_cursor), Some(LISTED_1_3_5));
    }

    /// UID 2 is on the retry list, its fetch stays malformed, and it has left
    /// All Mail: it is removed, and the next delta doesn't fetch it again.
    #[tokio::test]
    async fn gmail_delta_drops_a_removed_uid_from_the_retry_list() {
        let factory = gmail_all_mail_after_deletes(4, 2, vec![1, 3]).with_mailbox_fetch_results(
            "All Mail",
            vec![1, 3],
            vec![
                Err(error::ImapProviderError::MalformedFetchResponse),
                Err(error::ImapProviderError::MalformedFetchResponse),
            ],
        );
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let batch = provider
            .sync_messages(&gmail_retry_cursor(4, vec![2]))
            .await
            .unwrap();

        assert_eq!(batch.deleted_provider_ids, vec!["All Mail:2"]);
        assert_eq!(gmail_state(&batch.next_cursor).2, Vec::<u32>::new());
    }

    fn all_mail_cursor(uid_next: u32) -> SyncCursor {
        imap_cursor_mailboxes(vec![ImapMailboxCursor {
            mailbox: "All Mail".into(),
            uid_validity: 1,
            uid_next,
            highest_modseq: None,
        }])
    }

    /// Two pages and a bit of gaps: three deltas, each at most a page, and
    /// together every gap once, in order.
    #[tokio::test]
    async fn gmail_delta_walks_removals_a_page_at_a_time() {
        let page = u32::try_from(GMAIL_REMOVALS_PER_DELTA).unwrap();
        let uid_next = 2 * page + 10;
        let kept = [1, page + 5, uid_next - 1];
        let provider = ImapProvider::with_session_factory(
            AccountId::new(),
            test_config(),
            Box::new(gmail_all_mail_after_deletes(uid_next, 3, kept.to_vec())),
        );

        let mut cursor = all_mail_cursor(uid_next);
        let mut removed = Vec::new();
        let mut deltas = 0;
        loop {
            let batch = provider.sync_messages(&cursor).await.unwrap();
            deltas += 1;
            assert!(batch.deleted_provider_ids.len() <= GMAIL_REMOVALS_PER_DELTA);
            removed.extend(batch.deleted_provider_ids);
            cursor = batch.next_cursor;
            if !batch.has_more {
                break;
            }
            assert!(deltas < 5, "the walk never ended");
        }

        assert_eq!(deltas, 3);
        let gaps: Vec<String> = (2..uid_next)
            .filter(|uid| !kept.contains(uid))
            .map(|uid| format!("All Mail:{uid}"))
            .collect();
        assert_eq!(removed, gaps);
    }

    /// UID 3 leaves after the first delta walked past it: the next delta
    /// starts the walk again from the bottom, and lists it.
    #[tokio::test]
    async fn gmail_delta_walks_again_once_walked_mail_leaves() {
        let page = u32::try_from(GMAIL_REMOVALS_PER_DELTA).unwrap();
        let uid_next = page + 20;
        let first = ImapProvider::with_session_factory(
            AccountId::new(),
            test_config(),
            Box::new(gmail_all_mail_after_deletes(
                uid_next,
                3,
                vec![1, 3, page + 15],
            )),
        )
        .sync_messages(&all_mail_cursor(uid_next))
        .await
        .unwrap();
        assert!(first.has_more);
        assert!(!first
            .deleted_provider_ids
            .contains(&"All Mail:3".to_string()));

        let second = ImapProvider::with_session_factory(
            AccountId::new(),
            test_config(),
            Box::new(gmail_all_mail_after_deletes(
                uid_next,
                2,
                vec![1, page + 15],
            )),
        )
        .sync_messages(&first.next_cursor)
        .await
        .unwrap();

        assert_eq!(
            second.deleted_provider_ids[..2],
            ["All Mail:2", "All Mail:3"]
        );
    }

    #[tokio::test]
    async fn gmail_delta_removes_nothing_on_an_empty_search() {
        let removed = gmail_delta_removals(6, gmail_all_mail_after_deletes(6, 0, vec![])).await;
        assert!(removed.is_empty(), "{removed:?}");
    }

    #[tokio::test]
    async fn gmail_delta_removes_nothing_on_a_search_shorter_than_exists() {
        let removed = gmail_delta_removals(6, gmail_all_mail_after_deletes(6, 3, vec![1])).await;
        assert!(removed.is_empty(), "{removed:?}");
    }

    #[tokio::test]
    async fn gmail_delta_removes_nothing_when_the_search_fails() {
        let factory = gmail_all_mail_after_deletes(6, 3, vec![1, 3, 5]).with_failing_uid_search();
        let removed = gmail_delta_removals(6, factory).await;
        assert!(removed.is_empty(), "{removed:?}");
    }

    #[tokio::test]
    async fn generic_backfill_rejects_a_generation_change_on_reconnect() {
        assert_fetch_reconnect_stays_in_generation(false).await;
    }

    #[tokio::test]
    async fn gmail_delta_rejects_a_generation_change_on_reconnect() {
        assert_fetch_reconnect_stays_in_generation(true).await;
    }

    async fn assert_fetch_reconnect_stays_in_generation(gmail: bool) {
        let (mailbox, special_use, cursor, range, query) = if gmail {
            let cursor = imap_cursor_mailboxes(vec![ImapMailboxCursor {
                mailbox: "All Mail".into(),
                uid_validity: 1,
                uid_next: 8,
                highest_modseq: None,
            }]);
            (
                "All Mail",
                "\\All",
                cursor,
                "8:*",
                ImapProvider::gmail_fetch_query(),
            )
        } else {
            (
                "INBOX",
                "\\Inbox",
                SyncCursor::empty(),
                "8",
                ImapProvider::imap_fetch_query(),
            )
        };
        let factory = MockImapSessionFactory::new(
            mailbox_info(2, 9, 1),
            vec![],
            vec![folder_info(mailbox, Some(special_use))],
        )
        .with_capabilities(ImapCapabilities {
            x_gm_ext_1: gmail,
            ..Default::default()
        })
        .with_select_responses(vec![mailbox_info(1, 9, 1)])
        .with_mailbox_fetch_results(
            mailbox,
            vec![8],
            vec![
                Err(error::ImapProviderError::MalformedFetchResponse),
                Ok(vec![make_fetched_message(
                    8,
                    "New generation",
                    "alice@example.com",
                )]),
            ],
        );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let result = provider.sync_messages(&cursor).await;
        assert!(
            matches!(result, Err(mxr_core::MxrError::Provider(detail))
                if detail.contains("UIDVALIDITY changed (was 1, now 2)")),
            "{mailbox} must stop before fetching from the new generation",
        );
        let commands = &log.lock().unwrap().commands;
        let fetch = commands
            .iter()
            .position(|command| command.starts_with("UID FETCH"))
            .unwrap();
        assert_eq!(
            commands[fetch..],
            [
                format!("UID FETCH {range} {query}"),
                format!("SELECT {mailbox}")
            ]
        );
    }

    #[tokio::test]
    async fn delta_sync_hands_a_uid_validity_change_to_the_paged_backfill() {
        let msg = make_fetched_message(1, "After reset", "alice@example.com");
        let factory = MockImapSessionFactory::new(mailbox_info(2, 2, 1), vec![vec![msg]], vec![]);
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let handoff = provider.sync_messages(&imap_cursor(1, 100)).await.unwrap();

        assert!(handoff.upserted.is_empty());
        assert!(handoff.has_more);
        assert!(provider.is_backfill_cursor(&handoff.next_cursor));

        let page = provider.sync_messages(&handoff.next_cursor).await.unwrap();

        assert_eq!(page.upserted.len(), 1);
        assert_eq!(page.upserted[0].envelope.subject, "After reset");
        assert!(!page.has_more);
        assert_eq!(decoded_imap_inbox(&page.next_cursor).uid_validity, 2);
    }

    #[tokio::test]
    async fn gmail_uid_validity_change_refetches_all_mail_page_by_page() {
        let first_page = make_fetched_message(1, "First page", "alice@example.com");
        let second_page = make_fetched_message(501, "Second page", "bob@example.com");
        let factory = MockImapSessionFactory::new(
            mailbox_info(2, 502, 501),
            vec![],
            vec![folder_info("All Mail", Some("\\All"))],
        )
        .with_capabilities(ImapCapabilities {
            x_gm_ext_1: true,
            ..Default::default()
        })
        .with_mailbox_fetches("All Mail", vec![vec![first_page], vec![second_page]]);
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));
        let cursor = imap_cursor_mailboxes(vec![ImapMailboxCursor {
            mailbox: "All Mail".into(),
            uid_validity: 1,
            uid_next: 900,
            highest_modseq: None,
        }]);

        let handoff = provider.sync_messages(&cursor).await.unwrap();
        assert!(handoff.upserted.is_empty());
        assert!(handoff.has_more);
        assert!(provider.is_backfill_cursor(&handoff.next_cursor));

        let first = provider.sync_messages(&handoff.next_cursor).await.unwrap();
        assert_eq!(first.upserted[0].envelope.provider_id, "All Mail:1");
        assert!(first.has_more);
        assert!(provider.is_backfill_cursor(&first.next_cursor));

        let second = provider.sync_messages(&first.next_cursor).await.unwrap();
        assert_eq!(second.upserted[0].envelope.provider_id, "All Mail:501");
        assert!(!second.has_more);
        assert!(!provider.is_backfill_cursor(&second.next_cursor));
        assert_eq!(
            decoded_imap_mailboxes(&second.next_cursor)[0].uid_validity,
            2
        );

        let commands = log.lock().unwrap().commands.clone();
        assert!(!commands
            .iter()
            .any(|command| command.contains("UID FETCH 1:*")));
        assert!(commands
            .iter()
            .any(|command| command.contains("UID FETCH 1:500")));
    }

    fn gmail_backfill_after_first_page() -> SyncCursor {
        ImapCursor::new_backfill(
            ImapMailboxCursor {
                mailbox: "All Mail".into(),
                uid_validity: 1,
                uid_next: 1002,
                highest_modseq: None,
            },
            501,
            1001,
            true,
            Some(3),
            None,
        )
        .encode()
    }

    #[tokio::test]
    async fn gmail_backfill_restarts_at_uid_one_with_the_new_generation_horizon() {
        let messages = [501, 1, 501, 1001].map(|uid| {
            vec![make_fetched_message(
                uid,
                "Page message",
                "alice@example.com",
            )]
        });
        let factory = MockImapSessionFactory::new(mailbox_info(2, 1301, 1300), vec![], vec![])
            .with_select_responses(vec![
                mailbox_info(1, 1002, 1001),
                mailbox_info(2, 1201, 1200),
            ])
            .with_mailbox_fetches("All Mail", messages.into());
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));
        let mut cursor = gmail_backfill_after_first_page();

        for (uid, validity, next_page) in [
            (501, 1, Some((1001, 1001, Some(3)))),
            (1, 2, Some((501, 1200, None))),
            (501, 2, Some((1001, 1200, None))),
            (1001, 2, None),
        ] {
            let batch = provider.sync_messages(&cursor).await.unwrap();
            assert_eq!(batch.upserted.len(), 1);
            assert_eq!(
                batch.upserted[0].envelope.provider_id,
                format!("All Mail:{uid}")
            );
            assert_eq!(batch.has_more, next_page.is_some());
            cursor = batch.next_cursor;
            let decoded = ImapCursor::decode(&cursor).unwrap().unwrap();
            assert_eq!(
                decoded.backfill().map(|backfill| (
                    backfill.next_uid,
                    backfill.end_uid,
                    backfill.min_failed_uid,
                )),
                next_page
            );
            let mailbox = &decoded.into_mailboxes()[0];
            assert_eq!(mailbox.uid_validity, validity);
            if next_page.is_none() {
                assert_eq!(mailbox.uid_next, 1201);
            }
        }

        let expected_commands = ["501:1000", "1:500", "501:1000", "1001:1200"]
            .into_iter()
            .flat_map(|range| {
                [
                    "CAPABILITY".into(),
                    "SELECT All Mail".into(),
                    format!("UID FETCH {range} {}", ImapProvider::gmail_fetch_query()),
                    "LOGOUT".into(),
                ]
            })
            .collect::<Vec<_>>();
        assert_eq!(log.lock().unwrap().commands, expected_commands);
    }

    #[tokio::test]
    async fn gmail_backfill_rejects_a_new_generation_after_fetch_reconnect() {
        let factory = MockImapSessionFactory::new(mailbox_info(2, 1201, 1200), vec![], vec![])
            .with_select_responses(vec![mailbox_info(1, 1002, 1001)])
            .with_mailbox_fetch_results(
                "All Mail",
                vec![501],
                vec![
                    Err(error::ImapProviderError::MalformedFetchResponse),
                    Ok(vec![make_fetched_message(
                        1,
                        "After reset",
                        "alice@example.com",
                    )]),
                ],
            );
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));
        let cursor = gmail_backfill_after_first_page();
        let fetch_query = ImapProvider::gmail_fetch_query();

        let result = provider.sync_messages(&cursor).await;
        assert!(matches!(result, Err(mxr_core::MxrError::Provider(detail))
            if detail.contains("UIDVALIDITY changed (was 1, now 2)")));
        assert_eq!(
            std::mem::take(&mut log.lock().unwrap().commands),
            [
                "CAPABILITY".into(),
                "SELECT All Mail".into(),
                format!("UID FETCH 501:1000 {fetch_query}"),
                "SELECT All Mail".into(),
            ]
        );

        let retry = provider.sync_messages(&cursor).await.unwrap();
        assert_eq!(retry.upserted.len(), 1);
        assert_eq!(retry.upserted[0].envelope.provider_id, "All Mail:1");
        let decoded = ImapCursor::decode(&retry.next_cursor).unwrap().unwrap();
        let backfill = decoded.backfill().unwrap();
        assert_eq!(backfill.mailbox.uid_validity, 2);
        assert_eq!(backfill.next_uid, 501);
        assert_eq!(backfill.end_uid, 1200);
        assert_eq!(
            log.lock().unwrap().commands,
            [
                "CAPABILITY".into(),
                "SELECT All Mail".into(),
                format!("UID FETCH 1:500 {fetch_query}"),
                "LOGOUT".into(),
            ]
        );
    }

    #[tokio::test]
    async fn uid_validity_change_in_one_folder_keeps_the_delta_for_the_others() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(2, 6, 2),
            vec![
                vec![make_fetched_message(
                    5,
                    "New inbox mail",
                    "alice@example.com",
                )],
                vec![make_fetched_message(1, "Archived", "bob@example.com")],
            ],
            vec![
                folder_info("INBOX", Some("\\Inbox")),
                folder_info("Archive", Some("\\Archive")),
            ],
        );
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));
        let cursor = imap_cursor_mailboxes(vec![
            ImapMailboxCursor {
                mailbox: "INBOX".into(),
                uid_validity: 2,
                uid_next: 5,
                highest_modseq: None,
            },
            ImapMailboxCursor {
                mailbox: "Archive".into(),
                uid_validity: 1,
                uid_next: 900,
                highest_modseq: None,
            },
        ]);

        let batch = provider.sync_messages(&cursor).await.unwrap();

        assert_eq!(batch.upserted.len(), 1);
        assert_eq!(batch.upserted[0].envelope.provider_id, "INBOX:5");
        assert!(batch.has_more);
        let state = ImapCursor::decode(&batch.next_cursor)
            .unwrap()
            .unwrap()
            .into_generic_backfill()
            .expect("the changed folder is handed to the backfill");
        assert_eq!(state.completed.len(), 1);
        assert_eq!(state.completed[0].mailbox, "INBOX");
        assert_eq!(state.completed[0].uid_next, 6);
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending[0].mailbox, "Archive");
    }

    #[tokio::test]
    async fn delta_sync_fails_when_select_omits_uid_validity() {
        let msg = make_fetched_message(1, "Refetched", "alice@example.com");
        let factory = MockImapSessionFactory::new(mailbox_info(0, 200, 1), vec![vec![msg]], vec![]);
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let error = provider
            .sync_messages(&imap_cursor(1, 100))
            .await
            .expect_err("a SELECT without UIDVALIDITY must not produce a cursor");

        assert!(error.to_string().contains("UIDVALIDITY"), "{error}");
    }

    #[tokio::test]
    async fn qresync_without_uid_validity_fails_before_fetching_changes() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 5, 4),
            vec![vec![make_fetched_message(
                3,
                "Changed",
                "alice@example.com",
            )]],
            vec![],
        )
        .with_capabilities(ImapCapabilities {
            condstore: true,
            qresync: true,
            ..Default::default()
        })
        .with_qresync(QresyncInfo {
            mailbox: MailboxInfo {
                uid_validity: 0,
                uid_next: 5,
                exists: 4,
                highest_modseq: Some(20),
            },
            vanished: vec![],
            changed: vec![3],
        });
        let log = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));
        let cursor = imap_cursor_mailboxes(vec![ImapMailboxCursor {
            mailbox: "INBOX".into(),
            uid_validity: 1,
            uid_next: 4,
            highest_modseq: Some(10),
        }]);

        let error = provider
            .sync_messages(&cursor)
            .await
            .expect_err("a QRESYNC reply without UIDVALIDITY must not produce a cursor");

        assert!(error.to_string().contains("UIDVALIDITY"), "{error}");
        let commands = log.lock().unwrap().commands.clone();
        assert!(
            !commands
                .iter()
                .any(|command| command.starts_with("UID FETCH")),
            "{commands:?}"
        );
    }

    #[tokio::test]
    async fn initial_sync_fails_when_select_omits_uid_validity() {
        let msg = make_fetched_message(1, "First", "alice@example.com");
        let factory = MockImapSessionFactory::new(
            mailbox_info(0, 2, 1),
            vec![vec![msg]],
            vec![folder_info("INBOX", Some("\\Inbox"))],
        );
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let error = provider
            .sync_messages(&SyncCursor::empty())
            .await
            .expect_err("a SELECT without UIDVALIDITY must not produce a cursor");

        assert!(error.to_string().contains("UIDVALIDITY"), "{error}");
    }

    #[tokio::test]
    async fn delta_sync_uid_diff_fallback_detects_deletes_without_qresync_or_condstore() {
        let factory = MockImapSessionFactory::new(
            MailboxInfo {
                uid_validity: 1,
                uid_next: 5,
                exists: 3,
                highest_modseq: None,
            },
            vec![],
            vec![],
        )
        .with_uid_search("INBOX", vec![1, 3, 4]);
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let cursor = imap_cursor(1, 5);

        let batch = provider.sync_messages(&cursor).await.unwrap();

        assert_eq!(batch.deleted_provider_ids, vec!["INBOX:2"]);
        assert!(batch.upserted.is_empty());

        let commands = log.lock().unwrap().commands.clone();
        assert!(
            commands.iter().any(|cmd| cmd == "UID SEARCH ALL"),
            "expected UID SEARCH ALL fallback; commands={commands:?}"
        );
    }

    #[tokio::test]
    async fn delta_sync_enables_qresync_and_tracks_vanished_messages() {
        let factory = MockImapSessionFactory::new(
            MailboxInfo {
                uid_validity: 1,
                uid_next: 5,
                exists: 4,
                highest_modseq: Some(20),
            },
            vec![
                vec![make_fetched_message(
                    3,
                    "Changed message",
                    "alice@example.com",
                )],
                vec![make_fetched_message(4, "Brand new", "bob@example.com")],
            ],
            vec![],
        )
        .with_capabilities(ImapCapabilities {
            condstore: true,
            qresync: true,
            utf8_accept: true,
            ..Default::default()
        })
        .with_qresync(QresyncInfo {
            mailbox: MailboxInfo {
                uid_validity: 1,
                uid_next: 5,
                exists: 4,
                highest_modseq: Some(20),
            },
            vanished: vec![2],
            changed: vec![3],
        });
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let cursor = imap_cursor_mailboxes(vec![ImapMailboxCursor {
            mailbox: "INBOX".into(),
            uid_validity: 1,
            uid_next: 4,
            highest_modseq: Some(10),
        }]);

        let batch = provider.sync_messages(&cursor).await.unwrap();

        assert_eq!(batch.deleted_provider_ids, vec!["INBOX:2"]);
        assert_eq!(batch.upserted.len(), 2);
        assert!(batch
            .upserted
            .iter()
            .any(|message| message.envelope.subject == "Changed message"));
        assert!(batch
            .upserted
            .iter()
            .any(|message| message.envelope.subject == "Brand new"));

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.contains(&"ENABLE QRESYNC UTF8=ACCEPT".to_string()));
        assert!(commands.contains(&"SELECT INBOX QRESYNC".to_string()));
    }

    /// A QRESYNC timeout leaves the response mid-flight on the wire, so the
    /// NO/BAD fallback (plain SELECT on the same session) must NOT run —
    /// the sync fails cleanly and retries on a fresh session instead of
    /// parsing the late QRESYNC responses as SELECT's reply.
    #[tokio::test]
    async fn qresync_timeout_fails_sync_instead_of_reusing_the_session() {
        let factory = MockImapSessionFactory::new(
            MailboxInfo {
                uid_validity: 1,
                uid_next: 5,
                exists: 4,
                highest_modseq: Some(20),
            },
            vec![],
            vec![],
        )
        .with_capabilities(ImapCapabilities {
            condstore: true,
            qresync: true,
            ..Default::default()
        })
        .with_qresync_timeout();
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let cursor = imap_cursor_mailboxes(vec![ImapMailboxCursor {
            mailbox: "INBOX".into(),
            uid_validity: 1,
            uid_next: 4,
            highest_modseq: Some(10),
        }]);

        let error = provider.sync_messages(&cursor).await.unwrap_err();
        assert!(
            error.to_string().contains("timed out"),
            "expected the timeout to surface, got: {error}"
        );

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.contains(&"SELECT INBOX QRESYNC".to_string()));
        assert!(
            !commands.contains(&"SELECT INBOX".to_string()),
            "fallback SELECT must not run on a timed-out session; commands: {commands:?}"
        );
    }

    #[tokio::test]
    async fn set_read_sends_correct_flags() {
        let factory = MockImapSessionFactory::new(mailbox_info(1, 2, 1), vec![], vec![]);
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        provider
            .apply_mutation(
                "mut-1",
                &mxr_core::Mutation::SetRead {
                    provider_message_id: "INBOX:42".to_string(),
                    read: true,
                },
            )
            .await
            .unwrap();

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.contains(&"SELECT INBOX".to_string()));
        assert!(commands.contains(&"UID STORE 42 +FLAGS (\\Seen)".to_string()));
    }

    #[tokio::test]
    async fn trash_refuses_when_uidplus_and_move_unavailable() {
        let factory = MockImapSessionFactory::new(mailbox_info(1, 2, 1), vec![], vec![]);
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let err = provider
            .apply_mutation(
                "mut-1",
                &mxr_core::Mutation::Trash {
                    provider_message_id: "INBOX:42".to_string(),
                },
            )
            .await
            .expect_err("trash without UIDPLUS or MOVE must fail");
        let message = err.to_string();
        assert!(
            message.contains("UIDPLUS"),
            "error should mention UIDPLUS requirement: {message}"
        );

        let commands = log.lock().unwrap().commands.clone();
        assert!(
            !commands.contains(&"EXPUNGE".to_string()),
            "must never issue bare EXPUNGE: {commands:?}"
        );
    }

    #[tokio::test]
    async fn trash_uses_uid_expunge_when_uidplus_is_available() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 2, 1),
            vec![],
            vec![folder_info("Trash", Some("\\Trash"))],
        )
        .with_capabilities(ImapCapabilities {
            uidplus: true,
            ..Default::default()
        });
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        provider
            .apply_mutation(
                "mut-1",
                &mxr_core::Mutation::Trash {
                    provider_message_id: "INBOX:42".to_string(),
                },
            )
            .await
            .unwrap();

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.contains(&"UID COPY 42 Trash".to_string()));
        assert!(commands.contains(&"UID EXPUNGE 42".to_string()));
        assert!(!commands.contains(&"EXPUNGE".to_string()));
    }

    #[tokio::test]
    async fn modify_labels_archive_moves_out_of_inbox() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 2, 1),
            vec![],
            vec![folder_info("Archive", Some("\\Archive"))],
        )
        .with_capabilities(ImapCapabilities {
            move_ext: true,
            ..Default::default()
        });
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        provider
            .apply_mutation(
                "mut-1",
                &mxr_core::Mutation::ModifyLabels {
                    provider_message_id: "INBOX:42".to_string(),
                    add: vec![],
                    remove: vec!["INBOX".to_string()],
                },
            )
            .await
            .unwrap();

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.contains(&"UID MOVE 42 Archive".to_string()));
        assert!(!commands.contains(&"UID STORE 42 +FLAGS (\\Deleted)".to_string()));
    }

    #[tokio::test]
    async fn fetch_attachment_extracts_bytes() {
        let raw = concat!(
            "From: alice@example.com\r\n",
            "To: bob@example.com\r\n",
            "Subject: Test\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=\"boundary2\"\r\n",
            "\r\n",
            "--boundary2\r\n",
            "Content-Type: text/plain\r\n",
            "\r\n",
            "See attached.\r\n",
            "--boundary2\r\n",
            "Content-Type: application/pdf; name=\"report.pdf\"\r\n",
            "Content-Disposition: attachment; filename=\"report.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "SGVsbG8gV29ybGQ=\r\n",
            "--boundary2--\r\n",
        );

        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 2, 1),
            vec![vec![FetchedMessage {
                uid: 10,
                flags: vec![],
                envelope: None,
                body: Some(raw.as_bytes().to_vec()),
                header: None,
                size: None,
                internal_date: None,
                gmail_labels: vec![],
                gmail_msg_id: None,
                gmail_thread_id: None,
            }]],
            vec![],
        );

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let bytes = provider.fetch_attachment("INBOX:10", "2").await.unwrap();
        assert!(!bytes.is_empty());
    }

    #[tokio::test]
    async fn set_keywords_rejects_injection_atoms() {
        for bad in ["x) (\\Deleted", "safe\r\n() (\\Deleted)"] {
            let factory = MockImapSessionFactory::new(mailbox_info(1, 2, 1), vec![], vec![]);
            let log = factory.log.clone();
            let provider = ImapProvider::with_session_factory(
                AccountId::new(),
                test_config(),
                Box::new(factory),
            );

            let err = provider
                .apply_mutation(
                    "mut-1",
                    &mxr_core::Mutation::SetKeywords {
                        provider_message_id: "INBOX:42".to_string(),
                        add: vec![bad.to_string()],
                        remove: vec![],
                    },
                )
                .await
                .expect_err("unsafe keyword must be rejected");
            assert!(
                err.to_string().contains("unsafe IMAP keyword"),
                "unexpected error: {err}"
            );

            let commands = log.lock().unwrap().commands.clone();
            assert!(
                !commands.iter().any(|c| c.contains("UID STORE")),
                "no UID STORE may be issued for a rejected keyword; commands={commands:?}"
            );
        }
    }

    #[tokio::test]
    async fn delta_sync_floors_cursor_to_unparsed_uid() {
        let good_a = make_fetched_message(4, "Parses A", "a@example.com");
        let unparseable = FetchedMessage {
            uid: 5,
            flags: vec![],
            envelope: None,
            body: None,
            header: None,
            size: None,
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };
        let good_b = make_fetched_message(6, "Parses B", "b@example.com");

        let factory = MockImapSessionFactory::new(
            MailboxInfo {
                uid_validity: 1,
                uid_next: 7,
                exists: 6,
                highest_modseq: None,
            },
            vec![vec![good_a, unparseable, good_b]],
            vec![],
        )
        .with_uid_search("INBOX", vec![1, 2, 3, 4, 5, 6]);

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let cursor = imap_cursor(1, 4);
        let batch = provider.sync_messages(&cursor).await.unwrap();

        assert_eq!(
            batch.upserted.len(),
            2,
            "the two parseable messages must still persist"
        );
        assert_eq!(
            decoded_imap_inbox(&batch.next_cursor).uid_next,
            5,
            "cursor uid_next must floor to the failed UID (5), not advance to 7"
        );
    }

    #[tokio::test]
    async fn append_sent_returns_mailbox_uid_when_server_reports_appenduid() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 1, 0),
            vec![],
            vec![
                folder_info("INBOX", Some("\\Inbox")),
                folder_info("Sent", Some("\\Sent")),
            ],
        )
        .with_append_uid(42);
        let commands = factory.log.clone();
        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        let result = provider
            .append_sent(
                b"From: me@test.com\r\nSubject: hi\r\n\r\nbody",
                chrono::Utc::now(),
            )
            .await
            .unwrap();

        assert_eq!(result, Some("Sent:42".to_string()));
        assert!(
            commands
                .lock()
                .unwrap()
                .commands
                .iter()
                .any(|c| c.starts_with("APPEND Sent (\\Seen)")),
            "APPEND must target the Sent folder with the \\Seen flag"
        );
    }

    #[tokio::test]
    async fn trash_uses_move_when_server_supports_it() {
        let factory = MockImapSessionFactory::new(
            mailbox_info(1, 2, 1),
            vec![],
            vec![folder_info("Trash", Some("\\Trash"))],
        )
        .with_capabilities(ImapCapabilities {
            move_ext: true,
            ..Default::default()
        });
        let log = factory.log.clone();

        let provider =
            ImapProvider::with_session_factory(AccountId::new(), test_config(), Box::new(factory));

        provider
            .apply_mutation(
                "mut-1",
                &mxr_core::Mutation::Trash {
                    provider_message_id: "INBOX:42".to_string(),
                },
            )
            .await
            .unwrap();

        let commands = log.lock().unwrap().commands.clone();
        assert!(commands.contains(&"UID MOVE 42 Trash".to_string()));
        assert!(!commands.contains(&"UID COPY 42 Trash".to_string()));
        assert!(!commands.contains(&"EXPUNGE".to_string()));
    }
}

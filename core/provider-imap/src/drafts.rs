use std::collections::BTreeSet;

use mxr_core::id::DraftId;
use mxr_core::types::{MailboxDraftPayload, ServerDraftLink, ServerDraftSnapshot};
use tracing::warn;

use crate::error::ImapProviderError;
use crate::session::ImapSession;
use crate::types::ImapCapabilities;
use crate::ImapProvider;

const IMAP_DRAFT_ID_PREFIX: &str = "imap-draft:";
const DRAFT_FLAGS: [&str; 2] = ["\\Draft", "\\Seen"];

pub fn format_imap_draft_id(local_draft_id: &DraftId, message_id_header: &str) -> String {
    let bare = normalize_bare_message_id(message_id_header);
    format!("{IMAP_DRAFT_ID_PREFIX}{}:{bare}", local_draft_id.as_str())
}

pub fn parse_imap_draft_id(
    provider_draft_id: &str,
) -> mxr_core::provider::Result<(String, String)> {
    let rest = provider_draft_id
        .strip_prefix(IMAP_DRAFT_ID_PREFIX)
        .ok_or_else(|| {
            mxr_core::MxrError::Provider(format!("Invalid IMAP draft id: {provider_draft_id}"))
        })?;
    let (local_id, bare_msg_id) = rest.split_once(':').ok_or_else(|| {
        mxr_core::MxrError::Provider(format!("Invalid IMAP draft id: {provider_draft_id}"))
    })?;
    if bare_msg_id.is_empty() {
        return Err(mxr_core::MxrError::Provider(format!(
            "IMAP draft id missing Message-ID: {provider_draft_id}"
        )));
    }
    Ok((local_id.to_string(), bare_msg_id.to_string()))
}

pub fn format_imap_draft_revision(mailbox: &str, uid_validity: u32, uid: u32) -> String {
    format!("{uid_validity}:{uid}:{mailbox}")
}

pub fn parse_imap_draft_revision(revision: &str) -> Option<(u32, u32, String)> {
    let mut parts = revision.splitn(3, ':');
    let uid_validity = parts.next()?.parse::<u32>().ok()?;
    let uid = parts.next()?.parse::<u32>().ok()?;
    let mailbox = parts.next()?.to_string();
    if mailbox.is_empty() {
        return None;
    }
    Some((uid_validity, uid, mailbox))
}

fn normalize_bare_message_id(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_string()
}

pub(crate) fn imap_quoted_search_value(value: &str) -> mxr_core::provider::Result<String> {
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err(mxr_core::MxrError::Provider(
            "IMAP draft search token must be non-empty and contain no control characters"
                .to_string(),
        ));
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!("\"{escaped}\""))
}

fn header_search_query(header_name: &str, value: &str) -> mxr_core::provider::Result<String> {
    let quoted = imap_quoted_search_value(value)?;
    Ok(format!("NOT DELETED HEADER {header_name} {quoted}"))
}

async fn find_matching_draft_uids(
    session: &mut dyn ImapSession,
    local_draft_id: &str,
    bare_msg_id: &str,
    include_draft_id_union: bool,
) -> mxr_core::provider::Result<BTreeSet<u32>> {
    let mut matched = BTreeSet::new();
    let msg_id_query = header_search_query("Message-ID", bare_msg_id)?;
    let msg_id_uids = session
        .uid_search(&msg_id_query)
        .await
        .map_err(mxr_core::MxrError::from)?;
    matched.extend(msg_id_uids);

    if (matched.is_empty() || include_draft_id_union) && !local_draft_id.is_empty() {
        let draft_id_query = header_search_query("X-Mxr-Draft-Id", local_draft_id)?;
        if let Ok(draft_id_uids) = session.uid_search(&draft_id_query).await {
            matched.extend(draft_id_uids);
        }
    }

    Ok(matched)
}

fn header_block_matches(raw: &[u8], expected_rev: &str, bare_msg_id: &str, local_id: &str) -> bool {
    let text = String::from_utf8_lossy(raw);
    let lower = text.to_ascii_lowercase();
    if !expected_rev.is_empty() && lower.contains(&expected_rev.to_ascii_lowercase()) {
        return true;
    }
    if !bare_msg_id.is_empty() && lower.contains(&bare_msg_id.to_ascii_lowercase()) {
        return true;
    }
    !local_id.is_empty() && lower.contains(&local_id.to_ascii_lowercase())
}

async fn locate_appended_uid(
    session: &mut dyn ImapSession,
    append_uid: Option<u32>,
    before_uid_next: u32,
    superseded_uids: &BTreeSet<u32>,
    payload: &MailboxDraftPayload<'_>,
    bare_msg_id: &str,
) -> mxr_core::provider::Result<Option<u32>> {
    if let Some(uid) = append_uid.filter(|uid| *uid > 0) {
        return Ok(Some(uid));
    }

    if !payload.revision_token.is_empty() {
        let rev_query = header_search_query("X-Mxr-Draft-Rev", payload.revision_token)?;
        let uids = session
            .uid_search(&rev_query)
            .await
            .map_err(mxr_core::MxrError::from)?;
        if let Some(uid) = uids.into_iter().max() {
            return Ok(Some(uid));
        }
    }

    let msg_id_query = header_search_query("Message-ID", bare_msg_id)?;
    let uids = session
        .uid_search(&msg_id_query)
        .await
        .map_err(mxr_core::MxrError::from)?;
    if let Some(uid) = uids
        .iter()
        .copied()
        .filter(|uid| !superseded_uids.contains(uid))
        .max()
        .or_else(|| uids.into_iter().max())
    {
        return Ok(Some(uid));
    }

    if before_uid_next > 0 {
        let range_query = format!("UID {before_uid_next}:* NOT DELETED");
        let candidates = session
            .uid_search(&range_query)
            .await
            .map_err(mxr_core::MxrError::from)?;
        let candidates: Vec<u32> = candidates
            .into_iter()
            .filter(|uid| !superseded_uids.contains(uid))
            .collect();
        if !candidates.is_empty() {
            let uid_set = ImapProvider::uid_set_of(&candidates);
            let fetched = session
                .uid_fetch(
                    &uid_set,
                    "(UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID X-MXR-DRAFT-ID X-MXR-DRAFT-REV)])",
                )
                .await
                .map_err(mxr_core::MxrError::from)?;
            let mut best: Option<u32> = None;
            for msg in fetched {
                if msg
                    .flags
                    .iter()
                    .any(|flag| flag.eq_ignore_ascii_case("\\Deleted"))
                {
                    continue;
                }
                let raw = msg.header.as_deref().or(msg.body.as_deref());
                if raw.is_some_and(|bytes| {
                    header_block_matches(
                        bytes,
                        payload.revision_token,
                        bare_msg_id,
                        &payload.local_draft_id.as_str(),
                    )
                }) {
                    best = Some(best.map_or(msg.uid, |current| current.max(msg.uid)));
                }
            }
            if best.is_some() {
                return Ok(best);
            }
        }
    }

    Ok(None)
}

async fn delete_draft_uids(
    session: &mut dyn ImapSession,
    capabilities: &ImapCapabilities,
    uids: &BTreeSet<u32>,
) -> mxr_core::provider::Result<()> {
    if uids.is_empty() {
        return Ok(());
    }
    let sorted: Vec<u32> = uids.iter().copied().collect();
    let uid_set = ImapProvider::uid_set_of(&sorted);
    if capabilities.uidplus {
        session
            .uid_store(&uid_set, "+FLAGS.SILENT (\\Deleted)")
            .await
            .map_err(mxr_core::MxrError::from)?;
        session
            .uid_expunge(&uid_set)
            .await
            .map_err(mxr_core::MxrError::from)?;
        return Ok(());
    }
    let pre_deleted = session
        .uid_search("DELETED")
        .await
        .map_err(mxr_core::MxrError::from)?;
    let has_unrelated_deleted = pre_deleted.iter().any(|uid| !uids.contains(uid));
    session
        .uid_store(&uid_set, "+FLAGS.SILENT (\\Deleted)")
        .await
        .map_err(mxr_core::MxrError::from)?;
    if has_unrelated_deleted {
        return Ok(());
    }
    let post_deleted = session
        .uid_search("DELETED")
        .await
        .map_err(mxr_core::MxrError::from)?;
    if post_deleted.iter().all(|uid| uids.contains(uid)) {
        session.expunge().await.map_err(mxr_core::MxrError::from)?;
    }
    Ok(())
}

impl ImapProvider {
    pub(crate) async fn save_imap_draft(
        &self,
        payload: &MailboxDraftPayload<'_>,
    ) -> mxr_core::provider::Result<ServerDraftLink> {
        let provider_draft_id =
            format_imap_draft_id(payload.local_draft_id, payload.message_id_header);
        self.upsert_imap_draft(&provider_draft_id, None, payload)
            .await
    }

    pub(crate) async fn update_imap_draft(
        &self,
        provider_draft_id: &str,
        previous_revision: Option<&str>,
        payload: &MailboxDraftPayload<'_>,
    ) -> mxr_core::provider::Result<ServerDraftLink> {
        let canonical_id = format_imap_draft_id(payload.local_draft_id, payload.message_id_header);
        let lookup_id = if provider_draft_id.starts_with(IMAP_DRAFT_ID_PREFIX) {
            provider_draft_id
        } else {
            canonical_id.as_str()
        };
        self.upsert_imap_draft(lookup_id, previous_revision, payload)
            .await
    }

    async fn upsert_imap_draft(
        &self,
        provider_draft_id: &str,
        previous_revision: Option<&str>,
        payload: &MailboxDraftPayload<'_>,
    ) -> mxr_core::provider::Result<ServerDraftLink> {
        let (local_id, bare_msg_id) = parse_imap_draft_id(provider_draft_id)?;
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::MxrError::from)?;
        Self::enable_session(&mut *session, &capabilities).await?;
        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let drafts_mailbox =
            Self::ensure_system_folder(&mut *session, "DRAFTS", None, "Drafts", &folders).await?;

        let before = session
            .select(&drafts_mailbox)
            .await
            .map_err(mxr_core::MxrError::from)?;

        let pre_append_uids =
            find_matching_draft_uids(&mut *session, &local_id, &bare_msg_id, true).await?;
        let mut superseded_uids = pre_append_uids.clone();
        if let Some((prev_validity, prev_uid, prev_mailbox)) =
            previous_revision.and_then(parse_imap_draft_revision)
        {
            if Self::mailbox_names_match(&prev_mailbox, &drafts_mailbox)
                && prev_validity == before.uid_validity
            {
                if pre_append_uids.is_empty() {
                    let _ = session.logout().await;
                    return Err(mxr_core::MxrError::NotFound(format!(
                        "IMAP draft {provider_draft_id} not found"
                    )));
                }
                if !pre_append_uids.contains(&prev_uid)
                    || pre_append_uids.iter().any(|uid| *uid != prev_uid)
                {
                    let _ = session.logout().await;
                    return Err(mxr_core::MxrError::Conflict(format!(
                        "IMAP draft {provider_draft_id} changed remotely before update"
                    )));
                }
                superseded_uids.insert(prev_uid);
            }
        }

        let append_uid = session
            .uid_append(&drafts_mailbox, &DRAFT_FLAGS, payload.rfc822)
            .await
            .map_err(mxr_core::MxrError::from)?;

        let after = session
            .select(&drafts_mailbox)
            .await
            .map_err(mxr_core::MxrError::from)?;
        let uid_validity = if after.uid_validity > 0 {
            after.uid_validity
        } else {
            before.uid_validity
        };

        let Some(new_uid) = locate_appended_uid(
            &mut *session,
            append_uid,
            before.uid_next,
            &superseded_uids,
            payload,
            &bare_msg_id,
        )
        .await?
        else {
            let _ = session.logout().await;
            return Err(mxr_core::MxrError::Provider(format!(
                "IMAP draft APPEND to {drafts_mailbox} succeeded but appended UID could not be verified"
            )));
        };

        let post_append_uids =
            find_matching_draft_uids(&mut *session, &local_id, &bare_msg_id, true).await?;
        if after.uid_validity == before.uid_validity {
            let concurrent_uids: BTreeSet<u32> = post_append_uids
                .iter()
                .copied()
                .filter(|uid| *uid != new_uid && !pre_append_uids.contains(uid))
                .collect();
            if !concurrent_uids.is_empty() {
                let rollback = BTreeSet::from([new_uid]);
                let _ = delete_draft_uids(&mut *session, &capabilities, &rollback).await;
                let _ = session.logout().await;
                return Err(mxr_core::MxrError::Conflict(format!(
                    "IMAP draft {provider_draft_id} changed concurrently during update"
                )));
            }
            superseded_uids.remove(&new_uid);
        } else if previous_revision.is_some() {
            let other_uids: BTreeSet<u32> = post_append_uids
                .into_iter()
                .filter(|uid| *uid != new_uid)
                .collect();
            if !other_uids.is_empty() {
                let rollback = BTreeSet::from([new_uid]);
                let _ = delete_draft_uids(&mut *session, &capabilities, &rollback).await;
                let _ = session.logout().await;
                return Err(mxr_core::MxrError::Conflict(format!(
                    "IMAP draft {provider_draft_id} mailbox UIDVALIDITY reset during update"
                )));
            }
            superseded_uids.clear();
        } else {
            superseded_uids = post_append_uids;
            superseded_uids.remove(&new_uid);
        }

        if !superseded_uids.is_empty() {
            if let Err(error) =
                delete_draft_uids(&mut *session, &capabilities, &superseded_uids).await
            {
                warn!(
                    mailbox = %drafts_mailbox,
                    %error,
                    "failed to remove superseded IMAP draft revisions after APPEND"
                );
            }
        }

        let _ = session.logout().await;

        let revision = Some(format_imap_draft_revision(
            &drafts_mailbox,
            uid_validity,
            new_uid,
        ));
        Ok(ServerDraftLink {
            provider_draft_id: provider_draft_id.to_string(),
            revision,
        })
    }

    pub(crate) async fn fetch_imap_draft_revision(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<String>> {
        let (local_id, bare_msg_id) = parse_imap_draft_id(provider_draft_id)?;
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let Some(drafts_mailbox) = Self::resolve_folder_for_label("DRAFTS", &folders) else {
            let _ = session.logout().await;
            return Ok(None);
        };
        let mb = session
            .select(&drafts_mailbox)
            .await
            .map_err(mxr_core::MxrError::from)?;
        let matched =
            find_matching_draft_uids(&mut *session, &local_id, &bare_msg_id, false).await?;
        let _ = session.logout().await;

        Ok(matched
            .into_iter()
            .max()
            .map(|uid| format_imap_draft_revision(&drafts_mailbox, mb.uid_validity, uid)))
    }

    pub(crate) async fn fetch_imap_draft(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<ServerDraftSnapshot>> {
        let (local_id, bare_msg_id) = parse_imap_draft_id(provider_draft_id)?;
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let Some(drafts_mailbox) = Self::resolve_folder_for_label("DRAFTS", &folders) else {
            let _ = session.logout().await;
            return Ok(None);
        };
        let mb = session
            .select(&drafts_mailbox)
            .await
            .map_err(mxr_core::MxrError::from)?;
        let matched =
            find_matching_draft_uids(&mut *session, &local_id, &bare_msg_id, false).await?;
        let Some(uid) = matched.into_iter().max() else {
            let _ = session.logout().await;
            return Ok(None);
        };
        let fetched = session
            .uid_fetch(&uid.to_string(), "(UID FLAGS BODY.PEEK[])")
            .await
            .map_err(mxr_core::MxrError::from)?;
        let _ = session.logout().await;

        let Some(message) = fetched.into_iter().find(|msg| msg.uid == uid) else {
            return Ok(None);
        };
        if message
            .flags
            .iter()
            .any(|flag| flag.eq_ignore_ascii_case("\\Deleted"))
        {
            return Ok(None);
        }
        let raw_rfc822 = message.body.ok_or_else(|| {
            mxr_core::MxrError::from(ImapProviderError::fetch_detail(format!(
                "IMAP draft UID {uid} returned no RFC822 body"
            )))
        })?;
        Ok(Some(ServerDraftSnapshot {
            revision: format_imap_draft_revision(&drafts_mailbox, mb.uid_validity, uid),
            raw_rfc822,
        }))
    }

    pub(crate) async fn delete_imap_draft(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<()> {
        let (local_id, bare_msg_id) = parse_imap_draft_id(provider_draft_id)?;
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let capabilities = session
            .capabilities()
            .await
            .map_err(mxr_core::MxrError::from)?;
        Self::enable_session(&mut *session, &capabilities).await?;
        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let Some(drafts_mailbox) = Self::resolve_folder_for_label("DRAFTS", &folders) else {
            let _ = session.logout().await;
            return Ok(());
        };
        let _ = session
            .select(&drafts_mailbox)
            .await
            .map_err(mxr_core::MxrError::from)?;
        let matched =
            find_matching_draft_uids(&mut *session, &local_id, &bare_msg_id, true).await?;
        if !matched.is_empty() {
            delete_draft_uids(&mut *session, &capabilities, &matched).await?;
        }
        let _ = session.logout().await;
        Ok(())
    }

    pub(crate) async fn has_imap_sent_message_id(
        &self,
        message_id_header: &str,
    ) -> mxr_core::provider::Result<bool> {
        let bare = normalize_bare_message_id(message_id_header);
        if bare.is_empty() {
            return Ok(false);
        }
        let mut session = self
            .session_factory
            .create_session()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let folders = session
            .list_folders()
            .await
            .map_err(mxr_core::MxrError::from)?;
        let Some(sent_mailbox) = Self::resolve_sent_folder(&folders) else {
            let _ = session.logout().await;
            return Err(mxr_core::MxrError::Provider(
                "IMAP server has no discoverable Sent folder to check for sent drafts".to_string(),
            ));
        };
        let _ = session
            .select(&sent_mailbox)
            .await
            .map_err(mxr_core::MxrError::from)?;
        let query = header_search_query("Message-ID", &bare)?;
        let matched = session
            .uid_search(&query)
            .await
            .map_err(mxr_core::MxrError::from)?;
        let _ = session.logout().await;
        Ok(!matched.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use mxr_core::id::{AccountId, DraftId};
    use mxr_core::provider::MailSyncProvider;
    use mxr_core::types::MailboxDraftPayload;

    use crate::config::ImapConfig;
    use crate::session::{
        GmailLabelStoreOp, GmailLabelToken, ImapSession, ImapSessionFactory,
        Result as SessionResult,
    };
    use crate::types::{
        FetchedMessage, FolderInfo, ImapCapabilities, MailboxInfo, NamespaceInfo, QresyncInfo,
    };
    use crate::ImapProvider;

    #[derive(Clone)]
    struct StoredImapMessage {
        uid: u32,
        flags: Vec<String>,
        body: Vec<u8>,
    }

    struct StatefulImapMailbox {
        special_use: Option<String>,
        uid_validity: u32,
        next_uid: u32,
        messages: BTreeMap<u32, StoredImapMessage>,
    }

    struct StatefulImapState {
        capabilities: ImapCapabilities,
        return_append_uid: bool,
        mailboxes: HashMap<String, StatefulImapMailbox>,
        commands: Vec<String>,
    }

    struct StatefulImapFactory {
        state: Arc<Mutex<StatefulImapState>>,
    }

    impl StatefulImapFactory {
        fn new(uidplus: bool, return_append_uid: bool, drafts_name: &str) -> Self {
            let mut mailboxes = HashMap::new();
            mailboxes.insert(
                "INBOX".to_string(),
                StatefulImapMailbox {
                    special_use: Some("\\Inbox".to_string()),
                    uid_validity: 10,
                    next_uid: 1,
                    messages: BTreeMap::new(),
                },
            );
            mailboxes.insert(
                drafts_name.to_string(),
                StatefulImapMailbox {
                    special_use: Some("\\Drafts".to_string()),
                    uid_validity: 100,
                    next_uid: 1,
                    messages: BTreeMap::new(),
                },
            );
            mailboxes.insert(
                "Sent Messages".to_string(),
                StatefulImapMailbox {
                    special_use: Some("\\Sent".to_string()),
                    uid_validity: 200,
                    next_uid: 1,
                    messages: BTreeMap::new(),
                },
            );
            Self {
                state: Arc::new(Mutex::new(StatefulImapState {
                    capabilities: ImapCapabilities {
                        uidplus,
                        ..Default::default()
                    },
                    return_append_uid,
                    mailboxes,
                    commands: Vec::new(),
                })),
            }
        }

        fn messages_in(&self, mailbox: &str) -> Vec<(u32, Vec<String>, Vec<u8>)> {
            let state = self.state.lock().unwrap();
            state
                .mailboxes
                .get(mailbox)
                .map(|mb| {
                    mb.messages
                        .values()
                        .map(|m| (m.uid, m.flags.clone(), m.body.clone()))
                        .collect()
                })
                .unwrap_or_default()
        }

        fn reset_uid_validity(&self, mailbox: &str, new_validity: u32) {
            let mut state = self.state.lock().unwrap();
            let mb = state.mailboxes.get_mut(mailbox).unwrap();
            mb.uid_validity = new_validity;
            let old: Vec<StoredImapMessage> = mb.messages.values().cloned().collect();
            mb.messages.clear();
            mb.next_uid = 1;
            for mut msg in old {
                msg.uid = mb.next_uid;
                mb.next_uid += 1;
                mb.messages.insert(msg.uid, msg);
            }
        }

        fn simulate_remote_replace(&self, mailbox: &str, new_body: Vec<u8>) -> u32 {
            let mut state = self.state.lock().unwrap();
            let mb = state.mailboxes.get_mut(mailbox).unwrap();
            mb.messages.clear();
            let uid = mb.next_uid;
            mb.next_uid += 1;
            mb.messages.insert(
                uid,
                StoredImapMessage {
                    uid,
                    flags: vec!["\\Draft".into(), "\\Seen".into()],
                    body: new_body,
                },
            );
            uid
        }

        fn simulate_remote_send(&self, drafts_mailbox: &str, sent_mailbox: &str, body: Vec<u8>) {
            let mut state = self.state.lock().unwrap();
            state
                .mailboxes
                .get_mut(drafts_mailbox)
                .unwrap()
                .messages
                .clear();
            let sent = state.mailboxes.get_mut(sent_mailbox).unwrap();
            let uid = sent.next_uid;
            sent.next_uid += 1;
            sent.messages.insert(
                uid,
                StoredImapMessage {
                    uid,
                    flags: vec!["\\Seen".into()],
                    body,
                },
            );
        }
    }

    struct StatefulImapSession {
        state: Arc<Mutex<StatefulImapState>>,
        selected: Option<String>,
    }

    fn parse_uid_set_list(uid_set: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for part in uid_set.split(',') {
            if let Some((start, end)) = part.split_once(':') {
                let s: u32 = start.parse().unwrap_or(0);
                let e: u32 = end.parse().unwrap_or(s);
                for uid in s..=e {
                    out.push(uid);
                }
            } else if let Ok(uid) = part.parse::<u32>() {
                out.push(uid);
            }
        }
        out
    }

    fn message_matches_header(body: &[u8], header_name: &str, needle: &str) -> bool {
        let text = String::from_utf8_lossy(body);
        let header_block = text.split("\r\n\r\n").next().unwrap_or(&text);
        let prefix = format!("{}:", header_name.to_ascii_lowercase());
        let needle_lower = needle.to_ascii_lowercase();
        header_block.lines().any(|line| {
            let lower = line.to_ascii_lowercase();
            lower.starts_with(&prefix) && lower.contains(&needle_lower)
        })
    }

    #[async_trait]
    impl ImapSession for StatefulImapSession {
        async fn capabilities(&mut self) -> SessionResult<ImapCapabilities> {
            Ok(self.state.lock().unwrap().capabilities.clone())
        }

        async fn enable(&mut self, _capabilities: &[&str]) -> SessionResult<()> {
            Ok(())
        }

        async fn namespace(&mut self) -> SessionResult<Option<NamespaceInfo>> {
            Ok(None)
        }

        async fn select(&mut self, mailbox: &str) -> SessionResult<MailboxInfo> {
            self.selected = Some(mailbox.to_string());
            let mut state = self.state.lock().unwrap();
            state.commands.push(format!("SELECT {mailbox}"));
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
        ) -> SessionResult<QresyncInfo> {
            let info = self.select(mailbox).await?;
            Ok(QresyncInfo {
                mailbox: info,
                vanished: Vec::new(),
                changed: Vec::new(),
            })
        }

        async fn uid_fetch(
            &mut self,
            uid_set: &str,
            query: &str,
        ) -> SessionResult<Vec<FetchedMessage>> {
            let mailbox = self.selected.clone().unwrap();
            let mut state = self.state.lock().unwrap();
            state.commands.push(format!("UID FETCH {uid_set} {query}"));
            let mb = state.mailboxes.get(&mailbox).unwrap();
            let requested = parse_uid_set_list(uid_set);
            let mut results = Vec::new();
            for uid in requested {
                if let Some(msg) = mb.messages.get(&uid) {
                    results.push(FetchedMessage {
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
            Ok(results)
        }

        async fn uid_search(&mut self, query: &str) -> SessionResult<Vec<u32>> {
            let mailbox = self.selected.clone().unwrap();
            let mut state = self.state.lock().unwrap();
            state.commands.push(format!("UID SEARCH {query}"));
            let mb = state.mailboxes.get(&mailbox).unwrap();
            if query.trim().eq_ignore_ascii_case("DELETED") {
                return Ok(mb
                    .messages
                    .values()
                    .filter(|msg| {
                        msg.flags
                            .iter()
                            .any(|f| f.eq_ignore_ascii_case("\\Deleted"))
                    })
                    .map(|msg| msg.uid)
                    .collect());
            }
            let require_not_deleted = query.contains("NOT DELETED");
            if let Some(rest) = query.split("HEADER ").nth(1) {
                let (header_name, value_part) = rest.split_once(' ').unwrap();
                let needle = value_part.trim().trim_matches('"');
                return Ok(mb
                    .messages
                    .values()
                    .filter(|msg| {
                        (!require_not_deleted
                            || !msg
                                .flags
                                .iter()
                                .any(|f| f.eq_ignore_ascii_case("\\Deleted")))
                            && message_matches_header(&msg.body, header_name, needle)
                    })
                    .map(|msg| msg.uid)
                    .collect());
            }
            Ok(mb
                .messages
                .values()
                .filter(|msg| {
                    !require_not_deleted
                        || !msg
                            .flags
                            .iter()
                            .any(|f| f.eq_ignore_ascii_case("\\Deleted"))
                })
                .map(|msg| msg.uid)
                .collect())
        }

        async fn uid_store(&mut self, uid_set: &str, flags: &str) -> SessionResult<()> {
            let mailbox = self.selected.clone().unwrap();
            let mut state = self.state.lock().unwrap();
            state.commands.push(format!("UID STORE {uid_set} {flags}"));
            let mb = state.mailboxes.get_mut(&mailbox).unwrap();
            for uid in parse_uid_set_list(uid_set) {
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
        ) -> SessionResult<()> {
            Ok(())
        }

        async fn uid_copy(&mut self, _uid_set: &str, _mailbox: &str) -> SessionResult<()> {
            Ok(())
        }

        async fn uid_move(&mut self, _uid_set: &str, _mailbox: &str) -> SessionResult<()> {
            Ok(())
        }

        async fn uid_append(
            &mut self,
            mailbox: &str,
            flags: &[&str],
            body: &[u8],
        ) -> SessionResult<Option<u32>> {
            let mut state = self.state.lock().unwrap();
            state
                .commands
                .push(format!("APPEND {mailbox} ({})", flags.join(" ")));
            let return_uid = state.return_append_uid;
            let mb = state.mailboxes.get_mut(mailbox).unwrap();
            let uid = mb.next_uid;
            mb.next_uid += 1;
            mb.messages.insert(
                uid,
                StoredImapMessage {
                    uid,
                    flags: flags.iter().map(|s| (*s).to_string()).collect(),
                    body: body.to_vec(),
                },
            );
            Ok(return_uid.then_some(uid))
        }

        async fn uid_expunge(&mut self, uid_set: &str) -> SessionResult<()> {
            let mailbox = self.selected.clone().unwrap();
            let mut state = self.state.lock().unwrap();
            state.commands.push(format!("UID EXPUNGE {uid_set}"));
            let targets = parse_uid_set_list(uid_set);
            let mb = state.mailboxes.get_mut(&mailbox).unwrap();
            mb.messages.retain(|uid, msg| {
                !(targets.contains(uid) && msg.flags.iter().any(|f| f == "\\Deleted"))
            });
            Ok(())
        }

        async fn expunge(&mut self) -> SessionResult<()> {
            let mailbox = self.selected.clone().unwrap();
            let mut state = self.state.lock().unwrap();
            state.commands.push("EXPUNGE".to_string());
            let mb = state.mailboxes.get_mut(&mailbox).unwrap();
            mb.messages
                .retain(|_, msg| !msg.flags.iter().any(|f| f == "\\Deleted"));
            Ok(())
        }

        async fn list_folders(&mut self) -> SessionResult<Vec<FolderInfo>> {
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

        async fn create_mailbox(&mut self, mailbox: &str) -> SessionResult<()> {
            let mut state = self.state.lock().unwrap();
            state
                .mailboxes
                .entry(mailbox.to_string())
                .or_insert(StatefulImapMailbox {
                    special_use: None,
                    uid_validity: 500,
                    next_uid: 1,
                    messages: BTreeMap::new(),
                });
            Ok(())
        }

        async fn rename_mailbox(&mut self, _old: &str, _new: &str) -> SessionResult<()> {
            Ok(())
        }

        async fn delete_mailbox(&mut self, _mailbox: &str) -> SessionResult<()> {
            Ok(())
        }

        async fn logout(&mut self) -> SessionResult<()> {
            Ok(())
        }
    }

    #[async_trait]
    impl ImapSessionFactory for StatefulImapFactory {
        async fn create_session(&self) -> SessionResult<Box<dyn ImapSession>> {
            Ok(Box::new(StatefulImapSession {
                state: self.state.clone(),
                selected: None,
            }))
        }
    }

    fn make_provider(factory: Arc<StatefulImapFactory>) -> ImapProvider {
        struct ArcFactory(Arc<StatefulImapFactory>);
        #[async_trait]
        impl ImapSessionFactory for ArcFactory {
            async fn create_session(&self) -> SessionResult<Box<dyn ImapSession>> {
                self.0.create_session().await
            }
        }
        ImapProvider::with_session_factory(
            AccountId::new(),
            ImapConfig::new(
                "imap.mail.me.com".to_string(),
                993,
                "sender@icloud.com".to_string(),
                "test-password".to_string(),
                true,
                true,
            ),
            Box::new(ArcFactory(factory)),
        )
    }

    fn raw_draft(
        draft_id: &DraftId,
        message_id: &str,
        rev_token: &str,
        subject: &str,
        body: &str,
    ) -> Vec<u8> {
        format!(
            "From: sender@icloud.com\r\nTo: alice@example.com\r\nSubject: {subject}\r\nMessage-ID: {message_id}\r\nX-Mxr-Draft-Id: {}\r\nX-Mxr-Draft-Rev: {rev_token}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}",
            draft_id.as_str()
        )
        .into_bytes()
    }

    #[tokio::test]
    async fn imap_draft_crud_replaces_in_place_without_duplicates_for_uidplus_and_non_uidplus() {
        for (uidplus, return_append_uid, drafts_folder) in
            [(true, true, "Apple Drafts"), (false, false, "Drafts")]
        {
            let factory = Arc::new(StatefulImapFactory::new(
                uidplus,
                return_append_uid,
                drafts_folder,
            ));
            let provider = make_provider(factory.clone());
            assert!(provider.supports_mailbox_drafts());

            let draft_id = DraftId::new();
            let message_id = "<draft-v1@icloud.com>";
            let body_v1 = raw_draft(&draft_id, message_id, "rev-1", "First", "Version one");
            let link1 = provider
                .save_mailbox_draft(&MailboxDraftPayload {
                    local_draft_id: &draft_id,
                    rfc822: &body_v1,
                    message_id_header: message_id,
                    revision_token: "rev-1",
                    thread_id: None,
                })
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                link1.revision.as_deref(),
                Some(format!("100:1:{drafts_folder}").as_str())
            );
            let stored1 = factory.messages_in(drafts_folder);
            assert_eq!(stored1.len(), 1);
            assert!(stored1[0].1.iter().any(|f| f == "\\Draft"));

            let body_v2 = raw_draft(&draft_id, message_id, "rev-2", "Second", "Version two");
            let link2 = provider
                .update_mailbox_draft(
                    &link1.provider_draft_id,
                    link1.revision.as_deref(),
                    &MailboxDraftPayload {
                        local_draft_id: &draft_id,
                        rfc822: &body_v2,
                        message_id_header: message_id,
                        revision_token: "rev-2",
                        thread_id: None,
                    },
                )
                .await
                .unwrap();
            assert_eq!(
                link2.revision.as_deref(),
                Some(format!("100:2:{drafts_folder}").as_str())
            );
            let stored2 = factory.messages_in(drafts_folder);
            assert_eq!(stored2.len(), 1);
            assert_eq!(stored2[0].0, 2);
            assert!(String::from_utf8_lossy(&stored2[0].2).contains("Version two"));

            factory.reset_uid_validity(drafts_folder, 250);
            let rev_after_reset = provider
                .fetch_mailbox_draft_revision(&link2.provider_draft_id)
                .await
                .unwrap();
            assert_eq!(
                rev_after_reset.as_deref(),
                Some(format!("250:1:{drafts_folder}").as_str())
            );

            let body_v3 = raw_draft(&draft_id, message_id, "rev-3", "Third", "Version three");
            let link3 = provider
                .update_mailbox_draft(
                    &link2.provider_draft_id,
                    link2.revision.as_deref(),
                    &MailboxDraftPayload {
                        local_draft_id: &draft_id,
                        rfc822: &body_v3,
                        message_id_header: message_id,
                        revision_token: "rev-3",
                        thread_id: None,
                    },
                )
                .await
                .unwrap();
            assert_eq!(
                link3.revision.as_deref(),
                Some(format!("250:2:{drafts_folder}").as_str())
            );
            assert_eq!(factory.messages_in(drafts_folder).len(), 1);

            let apple_mail_edit = format!(
                "From: sender@icloud.com\r\nTo: alice@example.com\r\nSubject: Edited in Apple Mail\r\nMessage-ID: {message_id}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nEdited on Mac"
            )
            .into_bytes();
            let remote_uid =
                factory.simulate_remote_replace(drafts_folder, apple_mail_edit.clone());
            let fetched = provider
                .fetch_mailbox_draft(&link3.provider_draft_id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                fetched.revision,
                format!("250:{remote_uid}:{drafts_folder}")
            );
            assert!(String::from_utf8_lossy(&fetched.raw_rfc822).contains("Edited on Mac"));

            factory.simulate_remote_send(drafts_folder, "Sent Messages", apple_mail_edit);
            assert!(provider
                .fetch_mailbox_draft_revision(&link3.provider_draft_id)
                .await
                .unwrap()
                .is_none());
            assert!(provider.has_sent_message_id(message_id).await.unwrap());

            provider
                .delete_mailbox_draft(&link3.provider_draft_id)
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn non_uidplus_cleanup_never_expunges_unrelated_deleted_messages_and_detects_conflicts() {
        let factory = Arc::new(StatefulImapFactory::new(false, false, "Drafts"));
        {
            let mut state = factory.state.lock().unwrap();
            let drafts = state.mailboxes.get_mut("Drafts").unwrap();
            let uid = drafts.next_uid;
            drafts.next_uid += 1;
            drafts.messages.insert(
                uid,
                StoredImapMessage {
                    uid,
                    flags: vec!["\\Draft".to_string(), "\\Deleted".to_string()],
                    body: b"From: other@icloud.com\r\nSubject: Unrelated\r\nMessage-ID: <unrelated@icloud.com>\r\n\r\nKeep me".to_vec(),
                },
            );
        }
        let provider = make_provider(factory.clone());
        let draft_id = DraftId::new();
        let message_id = "<safe-draft@icloud.com>";
        let v1 = raw_draft(&draft_id, message_id, "rev-1", "V1", "Body 1");
        let link1 = provider
            .save_mailbox_draft(&MailboxDraftPayload {
                local_draft_id: &draft_id,
                message_id_header: message_id,
                revision_token: "rev-1",
                rfc822: &v1,
                thread_id: None,
            })
            .await
            .unwrap()
            .unwrap();

        let v2 = raw_draft(&draft_id, message_id, "rev-2", "V2", "Body 2");
        let link2 = provider
            .update_mailbox_draft(
                &link1.provider_draft_id,
                link1.revision.as_deref(),
                &MailboxDraftPayload {
                    local_draft_id: &draft_id,
                    message_id_header: message_id,
                    revision_token: "rev-2",
                    rfc822: &v2,
                    thread_id: None,
                },
            )
            .await
            .unwrap();

        assert!(
            factory
                .messages_in("Drafts")
                .iter()
                .any(|m| String::from_utf8_lossy(&m.2).contains("unrelated@icloud.com")),
            "unrelated \\Deleted message must never be expunged on non-UIDPLUS server"
        );
        assert!(
            !factory
                .state
                .lock()
                .unwrap()
                .commands
                .iter()
                .any(|c| c == "EXPUNGE"),
            "bare EXPUNGE must not run when unrelated \\Deleted messages exist"
        );

        let apple_mail_edit = format!(
            "From: sender@icloud.com\r\nTo: alice@example.com\r\nSubject: Remote edit\r\nMessage-ID: {message_id}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nRemote body"
        )
        .into_bytes();
        let remote_uid = factory.simulate_remote_replace("Drafts", apple_mail_edit);

        let v3 = raw_draft(&draft_id, message_id, "rev-3", "V3", "Local body");
        let conflict = provider
            .update_mailbox_draft(
                &link2.provider_draft_id,
                link2.revision.as_deref(),
                &MailboxDraftPayload {
                    local_draft_id: &draft_id,
                    message_id_header: message_id,
                    revision_token: "rev-3",
                    rfc822: &v3,
                    thread_id: None,
                },
            )
            .await;
        assert!(
            matches!(conflict, Err(mxr_core::MxrError::Conflict(_))),
            "expected Conflict error, got {conflict:?}"
        );
        let fetched = provider
            .fetch_mailbox_draft(&link2.provider_draft_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fetched.revision, format!("100:{remote_uid}:Drafts"));
        assert!(String::from_utf8_lossy(&fetched.raw_rfc822).contains("Remote body"));
    }
}

#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use async_trait::async_trait;
use futures::stream::{self, StreamExt};
use mxr_core::{
    AccountId, Address, Draft, Label, LabelChange, LabelId, LabelKind, MailSendProvider,
    MailSyncProvider, MutateCaps, MutationFailure, MxrError, PushCaps, Role, SearchCaps,
    SendReceipt, SyncBatch, SyncCapabilities, SyncCaps, SyncCursor,
};
use tracing::{debug, warn};

use crate::client::{decode_attachment_data, GmailApi, GmailClient, MessageFormat};
use crate::cursor::GmailCursor;
use crate::error::GmailError;
use crate::parse::{
    apply_answered_flags_in_batch, attachment_part, calendar_metadata_from_attachment_bytes,
    extract_message_body_for_account, gmail_arrival, gmail_message_to_envelope, is_part_position,
};
use crate::send;
use mxr_core::types::SyncedMessage;

const GMAIL_PARSE_FANOUT_THRESHOLD: usize = 64;
const GMAIL_PARSE_FANOUT_MAX_CONCURRENCY: usize = 8;
/// The most ids Gmail's `messages.batchModify` takes in one request.
const BATCH_MODIFY_LIMIT: usize = 1000;
const SINGLE_MODIFY_CONCURRENCY: usize = 4;

fn not_submitted(phase: mxr_core::SendSubmissionPhase, error: GmailError) -> mxr_core::SendFailure {
    let retry_after_secs = match &error {
        GmailError::RateLimited {
            retry_after_secs, ..
        } => Some(*retry_after_secs),
        GmailError::AuthTemporary
        | GmailError::Http(_)
        | GmailError::Api {
            status: 500..=599, ..
        } => Some(60),
        _ => None,
    };
    mxr_core::SendFailure::NotSubmitted {
        phase,
        retry_after_secs,
        error: MxrError::from(error),
    }
}

fn classify_send_error(error: GmailError) -> mxr_core::SendFailure {
    use mxr_core::SendSubmissionPhase;
    match error {
        GmailError::NotSubmitted { phase, source } => not_submitted(phase, *source),
        error @ GmailError::RateLimited { .. } => {
            not_submitted(SendSubmissionPhase::ProviderResponse, error)
        }
        error @ (GmailError::AuthExpired
        | GmailError::NotFound(_)
        | GmailError::Api {
            status: 400 | 401 | 403 | 404 | 413 | 422,
            ..
        }) => not_submitted(SendSubmissionPhase::ProviderResponse, error),
        GmailError::Http(error) if error.is_builder() => mxr_core::SendFailure::NotSubmitted {
            phase: SendSubmissionPhase::Preparation,
            retry_after_secs: None,
            error: MxrError::Provider(error.to_string()),
        },
        other => mxr_core::SendFailure::Unknown(MxrError::from(other)),
    }
}

pub struct GmailProvider {
    account_id: AccountId,
    client: Box<dyn GmailApi>,
    receiver_verifier: mxr_mail_parse::receiver_arc::ReceiverVerifier,
}

impl GmailProvider {
    #[cfg(feature = "test-util")]
    pub fn with_test_receiver(
        mut self,
        verifier: mxr_mail_parse::receiver_arc::ReceiverVerifier,
    ) -> Self {
        self.receiver_verifier = verifier;
        self
    }

    async fn send_reply_thread_id(
        &self,
        draft: &Draft,
    ) -> Result<Option<String>, mxr_core::SendFailure> {
        let Some(headers) = draft.reply_headers.as_ref() else {
            return Ok(None);
        };
        if let Some(thread) = headers.thread_id.as_deref().filter(|id| !id.is_empty()) {
            return Ok(Some(thread.to_string()));
        }
        let parent = send::normalize_message_id(&headers.in_reply_to);
        if parent.is_empty() {
            return Ok(None);
        }
        self.client
            .list_messages(Some(&format!("rfc822msgid:{parent}")), None, 1)
            .await
            .map(|response| {
                response
                    .messages
                    .and_then(|messages| messages.into_iter().next())
                    .map(|message| message.thread_id)
            })
            .map_err(|error| not_submitted(mxr_core::SendSubmissionPhase::ThreadResolution, error))
    }

    pub fn new(account_id: AccountId, client: GmailClient) -> Self {
        Self {
            client: Box::new(client.with_account(&account_id)),
            account_id,
            receiver_verifier: Default::default(),
        }
    }

    #[cfg(test)]
    fn with_api(account_id: AccountId, client: Box<dyn GmailApi>) -> Self {
        Self {
            account_id,
            receiver_verifier: Default::default(),
            client,
        }
    }

    fn map_label(&self, gl: crate::types::GmailLabel) -> Label {
        let kind = match gl.label_type.as_deref() {
            Some("system") => LabelKind::System,
            _ => LabelKind::User,
        };

        let role = match gl.id.as_str() {
            "INBOX" => Some(Role::Inbox),
            "SENT" => Some(Role::Sent),
            "DRAFT" => Some(Role::Drafts),
            "TRASH" => Some(Role::Trash),
            "SPAM" => Some(Role::Spam),
            "IMPORTANT" => Some(Role::Important),
            "STARRED" => Some(Role::Starred),
            _ => None,
        };

        let color = gl.color.as_ref().and_then(|c| c.background_color.clone());

        Label {
            id: LabelId::from_scoped_provider_id(&self.account_id, "gmail", &gl.id),
            account_id: self.account_id.clone(),
            name: gl.name,
            kind,
            color,
            provider_id: gl.id,
            unread_count: gl.messages_unread.unwrap_or(0),
            total_count: gl.messages_total.unwrap_or(0),
            role,
        }
    }

    async fn parse_synced_messages(
        &self,
        messages: Vec<crate::types::GmailMessage>,
    ) -> Result<Vec<SyncedMessage>, MxrError> {
        let arc_ids: std::collections::HashSet<String> = messages
            .iter()
            .filter(|m| {
                m.payload
                    .as_ref()
                    .and_then(|p| p.headers.as_ref())
                    .is_some_and(|hs| hs.iter().any(|h| h.name.eq_ignore_ascii_case("ARC-Seal")))
            })
            .map(|m| m.id.clone())
            .collect();
        let parsed: Vec<(String, SyncedMessage)> = if messages.len() < GMAIL_PARSE_FANOUT_THRESHOLD
        {
            messages
                .into_iter()
                .filter_map(|message| {
                    let provider_message_id = message.id.clone();
                    parse_synced_message(self.account_id.clone(), message)
                        .map(|synced| (provider_message_id, synced))
                })
                .collect()
        } else {
            let concurrency = gmail_parse_concurrency_limit(messages.len());
            let account_id = self.account_id.clone();

            let results = stream::iter(messages.into_iter().enumerate().map(|(index, message)| {
                let account_id = account_id.clone();

                async move {
                    let provider_message_id = message.id.clone();
                    tokio::task::spawn_blocking(move || {
                        parse_synced_message(account_id, message).map(|synced| {
                            (provider_message_id, IndexedSyncedMessage { index, synced })
                        })
                    })
                    .await
                    .map_err(|error| {
                        MxrError::Provider(format!("gmail parse task failed: {error}"))
                    })
                }
            }))
            .buffer_unordered(concurrency)
            .collect::<Vec<_>>()
            .await;

            let mut parsed = Vec::new();
            for result in results {
                if let Some((provider_message_id, message)) = result? {
                    parsed.push((provider_message_id, message));
                }
            }
            parsed.sort_by_key(|(_, message)| message.index);

            parsed
                .into_iter()
                .map(|(provider_message_id, message)| (provider_message_id, message.synced))
                .collect()
        };

        // Invites whose iCalendar payload arrives only as an attachment leave
        // `metadata.calendar` empty after the synchronous body parse, because
        // Gmail keeps attachment bytes behind a separate fetch. Backfill those.
        let enrich_concurrency = gmail_parse_concurrency_limit(parsed.len());
        let arc_ids = &arc_ids;
        let mut enriched: Vec<(usize, SyncedMessage)> =
            stream::iter(parsed.into_iter().enumerate().map(
                |(index, (provider_message_id, mut synced))| async move {
                    if arc_ids.contains(&provider_message_id) {
                        self.verify_receiver(&provider_message_id, &mut synced)
                            .await;
                    }
                    self.enrich_calendar_from_attachment(&provider_message_id, &mut synced)
                        .await;
                    (index, synced)
                },
            ))
            .buffer_unordered(enrich_concurrency.min(5))
            .collect()
            .await;
        enriched.sort_by_key(|(index, _)| *index);

        Ok(enriched.into_iter().map(|(_, synced)| synced).collect())
    }

    /// When a message has no inline calendar metadata but carries a calendar
    /// attachment (`.ics` / `text/calendar` / `application/ics`), fetch that
    /// attachment and parse its iCalendar payload into `metadata.calendar`.
    ///
    async fn verify_receiver(&self, id: &str, synced: &mut SyncedMessage) {
        use base64::Engine;
        use mxr_mail_parse::receiver_arc::{ReceiverPolicy, MAX_RAW_BYTES};
        if synced.envelope.size_bytes > MAX_RAW_BYTES as u64 {
            return;
        }
        let Ok(message) = self.client.get_message(id, MessageFormat::Raw).await else {
            return;
        };
        let Some(encoded) = message.raw.filter(|s| s.len() <= MAX_RAW_BYTES * 4 / 3 + 8) else {
            return;
        };
        let Ok(raw) =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded.trim_end_matches('='))
        else {
            return;
        };
        synced.arrival = self
            .receiver_verifier
            .verify(
                &raw,
                &synced.envelope.from.email,
                ReceiverPolicy {
                    sealer: "google.com",
                    authserv_id: "mx.google.com",
                },
            )
            .await;
    }

    async fn attachment_bytes(
        &self,
        provider_message_id: &str,
        provider_attachment_id: &str,
    ) -> Result<Vec<u8>, GmailError> {
        if !is_part_position(provider_attachment_id) {
            return self
                .client
                .get_attachment(provider_message_id, provider_attachment_id)
                .await;
        }
        let message = self
            .client
            .get_message(provider_message_id, MessageFormat::Full)
            .await?;
        let body = attachment_part(&message, provider_attachment_id)
            .and_then(|part| part.body.as_ref())
            .ok_or_else(|| {
                GmailError::NotFound(format!(
                    "attachment part {provider_attachment_id:?} of message {provider_message_id}"
                ))
            })?;
        if let Some(token) = body.attachment_id.as_deref().filter(|id| !id.is_empty()) {
            return self.client.get_attachment(provider_message_id, token).await;
        }
        match body.data.as_deref() {
            Some(data) => decode_attachment_data(data),
            None if body.size.unwrap_or(0) == 0 => Ok(Vec::new()),
            None => Err(GmailError::Parse("Missing attachment data field".into())),
        }
    }

    /// A no-op for the common case (no calendar attachment, or calendar already
    /// parsed from an inline part), so it costs a network round-trip only for
    /// attachment-delivered invites.
    async fn enrich_calendar_from_attachment(
        &self,
        provider_message_id: &str,
        synced: &mut SyncedMessage,
    ) {
        if synced.body.metadata.calendar.is_some() {
            return;
        }
        let Some(provider_attachment_id) = synced
            .body
            .attachments
            .iter()
            .find(|attachment| attachment.is_calendar())
            .map(|attachment| attachment.provider_id.clone())
        else {
            return;
        };

        match self
            .attachment_bytes(provider_message_id, &provider_attachment_id)
            .await
        {
            Ok(bytes) => {
                synced.body.metadata.calendar = calendar_metadata_from_attachment_bytes(&bytes);
                if synced.body.metadata.calendar.is_none() {
                    warn!(
                        msg_id = %provider_message_id,
                        "calendar attachment did not parse into calendar metadata"
                    );
                }
            }
            Err(error) => {
                warn!(
                    msg_id = %provider_message_id,
                    error = %error,
                    "failed to fetch calendar attachment for calendar metadata"
                );
            }
        }
    }

    async fn initial_sync(&self) -> Result<SyncBatch, MxrError> {
        debug!("Starting initial sync for account {}", self.account_id);

        let mut all_messages = Vec::new();
        let mut page_token: Option<String> = None;
        let mut latest_history_id: Option<u64> = None;
        const MAX_INITIAL_MESSAGES: usize = 200;

        loop {
            let batch_size = (MAX_INITIAL_MESSAGES - all_messages.len()).min(100) as u32;
            if batch_size == 0 {
                tracing::info!(
                    "Initial sync: fetched {MAX_INITIAL_MESSAGES} messages, \
                     remaining pages will be backfilled in background"
                );
                break;
            }

            let resp = self
                .client
                .list_messages(None, page_token.as_deref(), batch_size)
                .await
                .map_err(MxrError::from)?;

            let refs = resp.messages.unwrap_or_default();
            if refs.is_empty() {
                break;
            }

            let ids: Vec<String> = refs.iter().map(|r| r.id.clone()).collect();
            let messages = self
                .client
                .batch_get_messages(&ids, MessageFormat::Full)
                .await
                .map_err(MxrError::from)?;

            for msg in &messages {
                if let Some(ref hid) = msg.history_id {
                    if let Ok(h) = hid.parse::<u64>() {
                        latest_history_id =
                            Some(latest_history_id.map_or(h, |cur: u64| cur.max(h)));
                    }
                }
            }
            all_messages.extend(self.parse_synced_messages(messages).await?);

            match resp.next_page_token {
                Some(token) => page_token = Some(token),
                None => {
                    page_token = None;
                    break;
                }
            }
        }

        let has_more = page_token.is_some();
        let next_cursor = match (latest_history_id, &page_token) {
            (Some(hid), Some(token)) => {
                tracing::info!(
                    history_id = hid,
                    "Initial sync producing GmailBackfill cursor for background sync"
                );
                GmailCursor::backfill(hid, token.clone()).encode()
            }
            (Some(hid), None) => {
                tracing::info!(
                    history_id = hid,
                    total = all_messages.len(),
                    "Initial sync complete — all messages fetched, delta-ready"
                );
                GmailCursor::delta(hid).encode()
            }
            _ => SyncCursor::empty(),
        };

        Ok(SyncBatch {
            upserted: all_messages,
            deleted_provider_ids: vec![],
            label_changes: vec![],
            flag_updates: vec![],
            next_cursor,
            has_more,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    async fn backfill_sync(
        &self,
        history_id: u64,
        page_token: &str,
    ) -> Result<SyncBatch, MxrError> {
        tracing::info!(
            "Backfill sync: fetching next page for account {}",
            self.account_id,
        );

        const BACKFILL_BATCH: u32 = 100;
        let resp = self
            .client
            .list_messages(None, Some(page_token), BACKFILL_BATCH)
            .await
            .map_err(MxrError::from)?;

        let refs = resp.messages.unwrap_or_default();
        if refs.is_empty() {
            return Ok(SyncBatch {
                upserted: vec![],
                deleted_provider_ids: vec![],
                label_changes: vec![],
                flag_updates: vec![],
                next_cursor: GmailCursor::delta(history_id).encode(),
                has_more: false,
                threads_changed: vec![],
                remaining_estimate: None,
            });
        }

        let ids: Vec<String> = refs.iter().map(|r| r.id.clone()).collect();
        debug!("Backfill: fetching {} messages (full)", ids.len());
        let messages = self
            .client
            .batch_get_messages(&ids, MessageFormat::Full)
            .await
            .map_err(MxrError::from)?;

        let synced = self.parse_synced_messages(messages).await?;

        let has_more = resp.next_page_token.is_some();
        let next_cursor = match resp.next_page_token {
            Some(token) => GmailCursor::backfill(history_id, token).encode(),
            None => GmailCursor::delta(history_id).encode(),
        };

        tracing::info!(fetched = synced.len(), has_more, "Backfill batch complete");

        Ok(SyncBatch {
            upserted: synced,
            deleted_provider_ids: vec![],
            label_changes: vec![],
            flag_updates: vec![],
            next_cursor,
            has_more,
            threads_changed: vec![],
            // No count worth showing: `messages.list` only offers
            // `resultSizeEstimate`, which Gmail itself documents as
            // approximate and which swings by thousands between pages.
            remaining_estimate: None,
        })
    }

    async fn delta_sync(&self, history_id: u64) -> Result<SyncBatch, MxrError> {
        debug!(
            history_id,
            "Starting delta sync for account {}", self.account_id
        );

        let mut upserted_ids = std::collections::HashSet::new();
        let mut deleted_ids = Vec::new();
        let mut label_changes = Vec::new();
        let mut latest_history_id = history_id;
        let mut page_token: Option<String> = None;

        loop {
            let resp = match self
                .client
                .list_history(history_id, page_token.as_deref())
                .await
            {
                Ok(resp) => resp,
                Err(GmailError::NotFound(body)) => {
                    warn!(
                        history_id,
                        account = %self.account_id,
                        error = %body,
                        "Gmail history cursor stale; surfacing SyncCursorExpired for daemon-side reset"
                    );
                    return Err(MxrError::SyncCursorExpired {
                        reason: format!("Gmail history cursor {history_id} past retention: {body}"),
                    });
                }
                Err(error) => return Err(MxrError::from(error)),
            };

            if let Some(ref hid) = resp.history_id {
                if let Ok(h) = hid.parse::<u64>() {
                    latest_history_id = latest_history_id.max(h);
                }
            }

            let records = resp.history.unwrap_or_default();
            for record in records {
                if let Some(added) = record.messages_added {
                    for a in added {
                        upserted_ids.insert(a.message.id);
                    }
                }

                if let Some(deleted) = record.messages_deleted {
                    for d in deleted {
                        deleted_ids.push(d.message.id);
                    }
                }

                if let Some(label_added) = record.labels_added {
                    for la in label_added {
                        label_changes.push(LabelChange {
                            provider_message_id: la.message.id,
                            added_labels: la.label_ids.unwrap_or_default(),
                            removed_labels: vec![],
                        });
                    }
                }

                if let Some(label_removed) = record.labels_removed {
                    for lr in label_removed {
                        label_changes.push(LabelChange {
                            provider_message_id: lr.message.id,
                            added_labels: vec![],
                            removed_labels: lr.label_ids.unwrap_or_default(),
                        });
                    }
                }
            }

            match resp.next_page_token {
                Some(token) => page_token = Some(token),
                None => break,
            }
        }

        let ids_to_fetch: Vec<String> = upserted_ids.into_iter().collect();
        let mut synced = Vec::new();

        if !ids_to_fetch.is_empty() {
            let messages = self
                .client
                .batch_get_messages(&ids_to_fetch, MessageFormat::Full)
                .await
                .map_err(MxrError::from)?;

            synced = self.parse_synced_messages(messages).await?;
        }

        Ok(SyncBatch {
            upserted: synced,
            deleted_provider_ids: deleted_ids,
            label_changes,
            flag_updates: vec![],
            next_cursor: GmailCursor::delta(latest_history_id).encode(),
            has_more: false,
            threads_changed: vec![],
            remaining_estimate: None,
        })
    }

    async fn apply_modify_labels(
        &self,
        provider_message_id: &str,
        add: &[String],
        remove: &[String],
    ) -> mxr_core::provider::Result<()> {
        let add_refs: Vec<&str> = add.iter().map(std::string::String::as_str).collect();
        let remove_refs: Vec<&str> = remove.iter().map(std::string::String::as_str).collect();
        self.client
            .modify_message(provider_message_id, &add_refs, &remove_refs)
            .await
            .map_err(MxrError::from)
    }

    async fn apply_trash(&self, provider_message_id: &str) -> mxr_core::provider::Result<()> {
        self.client
            .trash_message(provider_message_id)
            .await
            .map_err(MxrError::from)
    }

    async fn apply_set_read(
        &self,
        provider_message_id: &str,
        read: bool,
    ) -> mxr_core::provider::Result<()> {
        if read {
            self.client
                .modify_message(provider_message_id, &[], &["UNREAD"])
                .await
                .map_err(MxrError::from)
        } else {
            self.client
                .modify_message(provider_message_id, &["UNREAD"], &[])
                .await
                .map_err(MxrError::from)
        }
    }

    /// Gmail answers a whole batch with one error, so when it refuses the
    /// request each message is asked for alone and gets its own answer.
    async fn modify_one_by_one(
        &self,
        ids: &[String],
        add: &[&str],
        remove: &[&str],
    ) -> Vec<std::result::Result<(), MutationFailure>> {
        let calls: Vec<_> = ids
            .iter()
            .map(|id| self.modify_alone(id, add, remove))
            .collect();
        stream::iter(calls)
            .buffered(SINGLE_MODIFY_CONCURRENCY)
            .collect()
            .await
    }

    async fn modify_alone(
        &self,
        id: &str,
        add: &[&str],
        remove: &[&str],
    ) -> std::result::Result<(), MutationFailure> {
        self.client
            .modify_message(id, add, remove)
            .await
            .map_err(|error| {
                if proves_no_effect(&error) {
                    MutationFailure::NotAccepted(error.into())
                } else {
                    MutationFailure::Unknown(error.into())
                }
            })
    }

    async fn apply_set_starred(
        &self,
        provider_message_id: &str,
        starred: bool,
    ) -> mxr_core::provider::Result<()> {
        if starred {
            self.client
                .modify_message(provider_message_id, &["STARRED"], &[])
                .await
                .map_err(MxrError::from)
        } else {
            self.client
                .modify_message(provider_message_id, &[], &["STARRED"])
                .await
                .map_err(MxrError::from)
        }
    }
}

fn same_error(error: &MxrError) -> MxrError {
    match error {
        MxrError::RateLimited {
            retry_after_secs,
            detail,
        } => MxrError::RateLimited {
            retry_after_secs: *retry_after_secs,
            detail: detail.clone(),
        },
        MxrError::ProviderAuth(reason) => MxrError::ProviderAuth(reason.clone()),
        MxrError::Provider(reason) => MxrError::Provider(reason.clone()),
        other => MxrError::Provider(other.to_string()),
    }
}

fn proves_no_effect(error: &GmailError) -> bool {
    matches!(
        error,
        GmailError::NotSubmitted { .. }
            | GmailError::RateLimited { .. }
            | GmailError::AuthExpired
            | GmailError::Auth(_)
            | GmailError::Api { status: 403, .. }
    ) || error.is_final()
}

struct IndexedSyncedMessage {
    index: usize,
    synced: SyncedMessage,
}

fn gmail_parse_concurrency_limit(message_count: usize) -> usize {
    std::thread::available_parallelism()
        .map_or(4, std::num::NonZero::get)
        .min(GMAIL_PARSE_FANOUT_MAX_CONCURRENCY)
        .min(message_count.max(1))
}

fn parse_synced_message(
    account_id: AccountId,
    message: crate::types::GmailMessage,
) -> Option<SyncedMessage> {
    match gmail_message_to_envelope(&message, &account_id) {
        Ok(envelope) => {
            let body = extract_message_body_for_account(&message, &account_id);
            let arrival = gmail_arrival(&message, &envelope.from.email);
            Some(SyncedMessage {
                envelope,
                body,
                arrival,
            })
        }
        Err(error) => {
            warn!(
                msg_id = %message.id,
                error = %error,
                "Failed to parse message"
            );
            None
        }
    }
}

#[async_trait]
impl MailSyncProvider for GmailProvider {
    fn name(&self) -> &str {
        "gmail"
    }

    fn account_id(&self) -> &AccountId {
        &self.account_id
    }

    fn capabilities(&self) -> SyncCapabilities {
        SyncCapabilities {
            sync: SyncCaps {
                delta: true,
                native_threading: true,
            },
            mutate: MutateCaps {
                labels: true,
                batch_operations: true,
                custom_keywords: false,
            },
            search: SearchCaps { server_side: true },
            push: PushCaps { streaming: false },
        }
    }

    fn describe_cursor(&self, cursor: &SyncCursor) -> String {
        match GmailCursor::decode(cursor) {
            Ok(None) => "initial".to_string(),
            Ok(Some(c)) => c.describe(),
            Err(_) => format!("expired len={}", cursor.as_bytes().len()),
        }
    }

    fn is_backfill_cursor(&self, cursor: &SyncCursor) -> bool {
        matches!(GmailCursor::decode(cursor), Ok(Some(c)) if c.is_backfill())
    }

    async fn authenticate(&mut self) -> mxr_core::provider::Result<()> {
        Ok(())
    }

    async fn refresh_auth(&mut self) -> mxr_core::provider::Result<()> {
        Ok(())
    }

    async fn sync_labels(&self) -> mxr_core::provider::Result<Vec<Label>> {
        let resp = self.client.list_labels().await.map_err(MxrError::from)?;

        let gmail_labels = resp.labels.unwrap_or_default();
        let mut labels = Vec::with_capacity(gmail_labels.len());

        for gl in gmail_labels {
            labels.push(self.map_label(gl));
        }

        Ok(labels)
    }

    async fn sync_messages(&self, cursor: &SyncCursor) -> mxr_core::provider::Result<SyncBatch> {
        let mut batch = match GmailCursor::decode(cursor)? {
            None => self.initial_sync().await?,
            Some(decoded) => {
                let GmailCursor::V1(v) = decoded;
                match v.page_token {
                    Some(token) => self.backfill_sync(v.history_id, &token).await?,
                    None => self.delta_sync(v.history_id).await?,
                }
            }
        };
        apply_answered_flags_in_batch(&mut batch.upserted);
        Ok(batch)
    }

    async fn fetch_message(
        &self,
        provider_message_id: &str,
    ) -> mxr_core::provider::Result<Option<SyncedMessage>> {
        let message = self
            .client
            .get_message(provider_message_id, MessageFormat::Full)
            .await
            .map_err(MxrError::from)?;
        let has_arc = message
            .payload
            .as_ref()
            .and_then(|p| p.headers.as_ref())
            .is_some_and(|hs| hs.iter().any(|h| h.name.eq_ignore_ascii_case("ARC-Seal")));
        let mut synced = parse_synced_message(self.account_id.clone(), message);
        if let Some(ref mut synced) = synced {
            if has_arc {
                self.verify_receiver(provider_message_id, synced).await;
            }
            self.enrich_calendar_from_attachment(provider_message_id, synced)
                .await;
        }
        Ok(synced)
    }

    async fn fetch_attachment(
        &self,
        provider_message_id: &str,
        provider_attachment_id: &str,
    ) -> mxr_core::provider::Result<Vec<u8>> {
        self.attachment_bytes(provider_message_id, provider_attachment_id)
            .await
            .map_err(MxrError::from)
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
            mxr_core::Mutation::SetKeywords { .. } => Err(MxrError::Provider(
                "Custom IMAP keywords are not supported by the Gmail adapter; \
                 check capabilities().mutate.custom_keywords before issuing \
                 Mutation::SetKeywords"
                    .to_string(),
            )),
        }
    }

    fn label_group_limit(&self) -> usize {
        BATCH_MODIFY_LIMIT
    }

    async fn modify_labels_together(
        &self,
        _mutation_id: &str,
        provider_message_ids: &[String],
        add: &[String],
        remove: &[String],
    ) -> Vec<std::result::Result<(), MutationFailure>> {
        let add: Vec<&str> = add.iter().map(String::as_str).collect();
        let remove: Vec<&str> = remove.iter().map(String::as_str).collect();
        let mut outcomes = Vec::with_capacity(provider_message_ids.len());
        for ids in provider_message_ids.chunks(BATCH_MODIFY_LIMIT) {
            let answer = self.client.batch_modify_messages(ids, &add, &remove).await;
            match answer {
                Ok(()) => outcomes.extend(ids.iter().map(|_| Ok(()))),
                Err(error) if error.is_final() => {
                    outcomes.extend(self.modify_one_by_one(ids, &add, &remove).await);
                }
                Err(error) => {
                    let refused = proves_no_effect(&error);
                    let error = MxrError::from(error);
                    outcomes.extend(ids.iter().map(|_| {
                        let error = same_error(&error);
                        Err(if refused {
                            MutationFailure::NotAccepted(error)
                        } else {
                            MutationFailure::Unknown(error)
                        })
                    }));
                }
            }
        }
        outcomes
    }

    async fn create_label(
        &self,
        name: &str,
        color: Option<&str>,
    ) -> mxr_core::provider::Result<Label> {
        let label = self
            .client
            .create_label(name, color)
            .await
            .map_err(MxrError::from)?;
        Ok(self.map_label(label))
    }

    async fn rename_label(
        &self,
        provider_label_id: &str,
        new_name: &str,
    ) -> mxr_core::provider::Result<Label> {
        let label = self
            .client
            .rename_label(provider_label_id, new_name)
            .await
            .map_err(MxrError::from)?;
        Ok(self.map_label(label))
    }

    async fn delete_label(&self, provider_label_id: &str) -> mxr_core::provider::Result<()> {
        self.client
            .delete_label(provider_label_id)
            .await
            .map_err(MxrError::from)
    }

    async fn search_remote(&self, query: &str) -> mxr_core::provider::Result<Vec<String>> {
        let resp = self
            .client
            .list_messages(Some(query), None, 100)
            .await
            .map_err(MxrError::from)?;

        let ids = resp
            .messages
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.id)
            .collect();

        Ok(ids)
    }

    fn supports_mailbox_drafts(&self) -> bool {
        true
    }

    async fn resolve_mailbox_reply_thread_id(
        &self,
        draft: &Draft,
    ) -> mxr_core::provider::Result<Option<String>> {
        Ok(self.reply_thread_id(draft).await)
    }

    async fn save_mailbox_draft(
        &self,
        payload: &mxr_core::MailboxDraftPayload<'_>,
    ) -> mxr_core::provider::Result<Option<mxr_core::ServerDraftLink>> {
        let encoded = send::encode_for_gmail(payload.rfc822);
        let link = self
            .client
            .create_draft_link(&encoded, payload.thread_id)
            .await
            .map_err(MxrError::from)?;
        Ok(Some(link))
    }

    async fn update_mailbox_draft(
        &self,
        provider_draft_id: &str,
        previous_revision: Option<&str>,
        payload: &mxr_core::MailboxDraftPayload<'_>,
    ) -> mxr_core::provider::Result<mxr_core::ServerDraftLink> {
        if let Some(expected_revision) = previous_revision {
            match self
                .client
                .fetch_draft_revision(provider_draft_id)
                .await
                .map_err(MxrError::from)?
            {
                None => {
                    return Err(MxrError::NotFound(format!(
                        "Gmail draft {provider_draft_id} not found"
                    )));
                }
                Some(actual_revision) if actual_revision != expected_revision => {
                    return Err(MxrError::Conflict(format!(
                        "Gmail draft {provider_draft_id} changed remotely from {expected_revision} to {actual_revision}"
                    )));
                }
                Some(_) => {}
            }
        }
        let encoded = send::encode_for_gmail(payload.rfc822);
        self.client
            .update_draft_link(provider_draft_id, &encoded, payload.thread_id)
            .await
            .map_err(MxrError::from)
    }

    async fn fetch_mailbox_draft_revision(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<String>> {
        self.client
            .fetch_draft_revision(provider_draft_id)
            .await
            .map_err(MxrError::from)
    }

    async fn fetch_mailbox_draft(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<mxr_core::ServerDraftSnapshot>> {
        self.client
            .fetch_draft(provider_draft_id)
            .await
            .map_err(MxrError::from)
    }

    async fn delete_mailbox_draft(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<()> {
        self.client
            .delete_draft(provider_draft_id)
            .await
            .map_err(MxrError::from)
    }

    async fn has_sent_message_id(
        &self,
        message_id_header: &str,
    ) -> mxr_core::provider::Result<bool> {
        let expected = mxr_core::text::normalize_message_id_header(message_id_header);
        if expected.is_empty() || expected.chars().any(char::is_whitespace) {
            return Ok(false);
        }
        let found = self
            .client
            .list_messages(Some(&format!("in:sent rfc822msgid:{expected}")), None, 1)
            .await
            .map_err(MxrError::from)?;
        Ok(found.messages.is_some_and(|messages| !messages.is_empty()))
    }
}

impl GmailProvider {
    /// Gmail's native thread id for a reply draft.
    ///
    /// Gmail files drafts on a conversation only by `threadId`; the
    /// In-Reply-To/References headers in the MIME are not enough for drafts
    /// (they mostly are for sends). The compose path does not know the raw
    /// Gmail thread id, so when the draft carries none the parent is looked up
    /// by its RFC 5322 Message-ID. A miss or a lookup failure degrades to an
    /// unthreaded server draft. Actual sends use `send_reply_thread_id`, which
    /// retains a temporary lookup failure rather than dropping threading.
    async fn reply_thread_id(&self, draft: &Draft) -> Option<String> {
        let headers = draft.reply_headers.as_ref()?;
        if let Some(thread_id) = headers.thread_id.as_deref().filter(|id| !id.is_empty()) {
            return Some(thread_id.to_string());
        }
        let parent = send::normalize_message_id(&headers.in_reply_to);
        if parent.is_empty() {
            return None;
        }
        let query = format!("rfc822msgid:{parent}");
        match self.client.list_messages(Some(&query), None, 1).await {
            Ok(response) => {
                let thread_id = response
                    .messages
                    .and_then(|messages| messages.into_iter().next())
                    .map(|message| message.thread_id);
                if thread_id.is_none() {
                    debug!(
                        parent,
                        "reply parent not found in Gmail; draft will not be threaded"
                    );
                }
                thread_id
            }
            Err(error) => {
                warn!(parent, %error, "could not resolve Gmail thread for reply; continuing unthreaded");
                None
            }
        }
    }
}

#[async_trait]
impl MailSendProvider for GmailProvider {
    fn name(&self) -> &str {
        "gmail"
    }

    fn legacy_cooldown_retry_after_secs(&self, diagnostic: &str) -> Option<u64> {
        if !diagnostic.starts_with(
            "provider acceptance is uncertain: Rate limited by Gmail asked mxr to wait until ",
        ) || !diagnostic.contains(" UTC; Gmail ")
        {
            return None;
        }
        diagnostic
            .rsplit_once(" — retry after ")?
            .1
            .strip_suffix('s')?
            .parse()
            .ok()
    }

    fn supports_server_drafts(&self) -> bool {
        true
    }

    async fn resolve_reply_thread_id(
        &self,
        draft: &Draft,
    ) -> mxr_core::provider::Result<Option<String>> {
        Ok(self.reply_thread_id(draft).await)
    }

    async fn send(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> std::result::Result<SendReceipt, MxrError> {
        self.send_classified(draft, from, rfc2822_message_id)
            .await
            .map_err(mxr_core::SendFailure::into_error)
    }

    async fn send_classified(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> std::result::Result<SendReceipt, mxr_core::SendFailure> {
        let rfc2822 = send::build_rfc2822_async_with_id(draft, from, rfc2822_message_id)
            .await
            .map_err(|e| mxr_core::SendFailure::NotSubmitted {
                phase: mxr_core::SendSubmissionPhase::Preparation,
                retry_after_secs: None,
                error: MxrError::Provider(e.to_string()),
            })?;
        let encoded = send::encode_for_gmail(&rfc2822);
        let thread_id = self.send_reply_thread_id(draft).await?;

        let result = self
            .client
            .send_message(&encoded, thread_id.as_deref())
            .await
            .map_err(classify_send_error)?;

        let message_id = result["id"].as_str().map(std::string::ToString::to_string);

        Ok(SendReceipt {
            provider_message_id: message_id,
            sent_at: chrono::Utc::now(),
            rfc2822_message_id: rfc2822_message_id.to_string(),
        })
    }

    async fn reconcile_send(
        &self,
        rfc2822_message_id: &str,
        from: &Address,
    ) -> mxr_core::provider::Result<Option<SendReceipt>> {
        let expected = send::normalize_message_id(rfc2822_message_id);
        if expected.is_empty() || expected.chars().any(char::is_whitespace) {
            return Ok(None);
        }
        let found = self
            .client
            .list_messages(Some(&format!("in:sent rfc822msgid:{expected}")), None, 10)
            .await
            .map_err(MxrError::from)?;
        for reference in found.messages.unwrap_or_default() {
            let message = self
                .client
                .get_message(&reference.id, MessageFormat::Metadata)
                .await
                .map_err(MxrError::from)?;
            if !message
                .label_ids
                .as_ref()
                .is_some_and(|labels| labels.iter().any(|label| label == "SENT"))
            {
                continue;
            }
            let headers = message
                .payload
                .as_ref()
                .and_then(|payload| payload.headers.as_ref());
            let header = |name: &str| {
                headers
                    .and_then(|headers| {
                        headers
                            .iter()
                            .find(|header| header.name.eq_ignore_ascii_case(name))
                    })
                    .map(|header| header.value.as_str())
            };
            if !header("Message-ID").is_some_and(|id| send::normalize_message_id(id) == expected)
                || !header("From").is_some_and(|value| {
                    mxr_mail_parse::parse_address_list(value)
                        .iter()
                        .any(|address| address.email.eq_ignore_ascii_case(&from.email))
                })
            {
                continue;
            }
            return Ok(Some(SendReceipt {
                provider_message_id: Some(message.id),
                rfc2822_message_id: rfc2822_message_id.to_string(),
                sent_at: message
                    .internal_date
                    .and_then(|value| value.parse::<i64>().ok())
                    .and_then(chrono::DateTime::from_timestamp_millis)
                    .unwrap_or_else(chrono::Utc::now),
            }));
        }
        // Gmail indexing may lag. Absence can never prove non-acceptance.
        Ok(None)
    }

    async fn send_calendar_reply(
        &self,
        reply: &mxr_core::CalendarReplyMessage,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> mxr_core::provider::Result<SendReceipt> {
        let message = mxr_outbound::email::build_calendar_reply_message_with_id(
            reply,
            from,
            rfc2822_message_id,
        )
        .map_err(|e| MxrError::Provider(e.to_string()))?;
        let rfc2822 = mxr_outbound::email::format_message_for_gmail(&message);
        let encoded = send::encode_for_gmail(&rfc2822);

        let result = self
            .client
            .send_message(&encoded, None)
            .await
            .map_err(MxrError::from)?;

        Ok(SendReceipt {
            provider_message_id: result["id"].as_str().map(std::string::ToString::to_string),
            sent_at: chrono::Utc::now(),
            rfc2822_message_id: rfc2822_message_id.to_string(),
        })
    }

    async fn save_draft(
        &self,
        draft: &Draft,
        from: &Address,
    ) -> mxr_core::provider::Result<Option<String>> {
        let rfc2822 = send::build_draft_rfc2822_async(draft, from)
            .await
            .map_err(|e| MxrError::Provider(e.to_string()))?;
        let encoded = send::encode_for_gmail(&rfc2822);
        let thread_id = self.reply_thread_id(draft).await;

        let draft_id = self
            .client
            .create_draft(&encoded, thread_id.as_deref())
            .await
            .map_err(MxrError::from)?;

        Ok(Some(draft_id))
    }

    async fn update_draft(
        &self,
        provider_draft_id: &str,
        draft: &Draft,
        from: &Address,
    ) -> mxr_core::provider::Result<()> {
        let rfc2822 = send::build_draft_rfc2822_async(draft, from)
            .await
            .map_err(|e| MxrError::Provider(e.to_string()))?;
        let encoded = send::encode_for_gmail(&rfc2822);
        let thread_id = self.reply_thread_id(draft).await;

        self.client
            .update_draft(provider_draft_id, &encoded, thread_id.as_deref())
            .await
            .map_err(MxrError::from)
    }

    async fn fetch_draft_revision(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<String>> {
        self.client
            .fetch_draft_revision(provider_draft_id)
            .await
            .map_err(MxrError::from)
    }

    async fn fetch_draft(
        &self,
        provider_draft_id: &str,
    ) -> mxr_core::provider::Result<Option<mxr_core::ServerDraftSnapshot>> {
        self.client
            .fetch_draft(provider_draft_id)
            .await
            .map_err(MxrError::from)
    }

    async fn delete_draft(&self, provider_draft_id: &str) -> mxr_core::provider::Result<()> {
        self.client
            .delete_draft(provider_draft_id)
            .await
            .map_err(MxrError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::GmailError;
    use crate::types::*;
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    struct MockGmailApi {
        messages: HashMap<String, GmailMessage>,
        labels: Vec<GmailLabel>,
        modified: Mutex<Vec<String>>,
        refuses: Mutex<Option<String>>,
        batches: Arc<Mutex<Vec<Vec<String>>>>,
        batch_failure: Mutex<Option<GmailError>>,
        drafts: Mutex<HashMap<String, mxr_core::ServerDraftSnapshot>>,
        stale_history: bool,
        /// Every `list_messages` query string, so tests can assert on (or
        /// assert the absence of) the `rfc822msgid:` reply-parent lookup.
        list_queries: Arc<Mutex<Vec<Option<String>>>>,
        /// `threadId` handed to `create_draft` / `update_draft` /
        /// `send_message`, in call order.
        thread_ids: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl MockGmailApi {
        fn record_thread_id(&self, thread_id: Option<&str>) {
            self.thread_ids
                .lock()
                .unwrap()
                .push(thread_id.map(str::to_string));
        }
    }

    #[test]
    fn send_recovery_classification_keeps_pre_dispatch_and_uncertain_responses_distinct() {
        use mxr_core::{SendFailure, SendSubmissionPhase};
        assert!(matches!(
            not_submitted(
                SendSubmissionPhase::ThreadResolution,
                GmailError::Api {
                    status: 503,
                    body: "temporary read failure".into()
                }
            ),
            SendFailure::NotSubmitted {
                phase: SendSubmissionPhase::ThreadResolution,
                retry_after_secs: Some(60),
                ..
            }
        ));
        assert!(matches!(
            classify_send_error(GmailError::NotSubmitted {
                phase: SendSubmissionPhase::Cooldown,
                source: Box::new(GmailError::RateLimited {
                    retry_after_secs: 900,
                    detail: None
                }),
            }),
            SendFailure::NotSubmitted {
                phase: SendSubmissionPhase::Cooldown,
                retry_after_secs: Some(900),
                ..
            }
        ));
        assert!(matches!(
            classify_send_error(GmailError::NotSubmitted {
                phase: SendSubmissionPhase::Authentication,
                source: Box::new(GmailError::AuthTemporary),
            }),
            SendFailure::NotSubmitted {
                phase: SendSubmissionPhase::Authentication,
                retry_after_secs: Some(60),
                ..
            }
        ));
        for status in [400, 401, 403, 413, 422] {
            assert!(matches!(
                classify_send_error(GmailError::Api {
                    status,
                    body: "definite refusal".into()
                }),
                SendFailure::NotSubmitted {
                    phase: SendSubmissionPhase::ProviderResponse,
                    retry_after_secs: None,
                    ..
                }
            ));
        }
        for status in [500, 502, 503, 504] {
            assert!(matches!(
                classify_send_error(GmailError::Api {
                    status,
                    body: "acceptance ambiguous".into()
                }),
                SendFailure::Unknown(_)
            ));
        }
    }

    #[tokio::test]
    async fn send_recovery_reconciliation_requires_sent_label_message_id_and_sender() {
        use wiremock::{
            matchers::{method, path, query_param},
            Mock, MockServer, ResponseTemplate,
        };
        for change in [
            "match",
            "missing",
            "wrong_label",
            "wrong_message_id",
            "wrong_sender",
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/messages"))
                .and(query_param(
                    "q",
                    "in:sent rfc822msgid:approved@example.test",
                ))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(if change == "missing" {
                        json!({"messages":[]})
                    } else {
                        json!({"messages":[{"id":"sent-proof","threadId":"original"}]})
                    }),
                )
                .expect(1)
                .mount(&server)
                .await;
            if change != "missing" {
                Mock::given(method("GET")).and(path("/messages/sent-proof"))
                    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                        "id":"sent-proof", "threadId":"original", "internalDate":"1793016000000",
                        "labelIds": if change == "wrong_label" { vec!["INBOX"] } else { vec!["SENT"] },
                        "payload":{"headers":[
                            {"name":"Message-ID","value":if change == "wrong_message_id" { "<other@example.test>" } else { "<approved@example.test>" }},
                            {"name":"From","value": if change == "wrong_sender" { "Other <other@example.test>" } else { "Synthetic <me@example.test>" }}
                        ]}
                    }))).expect(1).mount(&server).await;
            }
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(500))
                .expect(0)
                .mount(&server)
                .await;
            let client =
                GmailClient::new(crate::auth::GmailAuth::for_test_token("synthetic-token"))
                    .with_base_url(server.uri());
            let provider = GmailProvider::new(AccountId::new(), client);
            let receipt = provider
                .reconcile_send(
                    "<approved@example.test>",
                    &Address {
                        name: None,
                        email: "me@example.test".into(),
                    },
                )
                .await
                .unwrap();
            assert_eq!(receipt.is_some(), change == "match", "{change}");
            if let Some(receipt) = receipt {
                assert_eq!(receipt.provider_message_id.as_deref(), Some("sent-proof"));
                assert_eq!(receipt.rfc2822_message_id, "<approved@example.test>");
            }
        }
    }

    async fn provider_for_message_with_parts(
        parts: serde_json::Value,
    ) -> (wiremock::MockServer, GmailProvider) {
        use wiremock::{
            matchers::{method, path, path_regex, query_param},
            Mock, MockServer, ResponseTemplate,
        };
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/messages/msg-1"))
            .and(query_param("format", "full"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "msg-1",
                "threadId": "thread-1",
                "payload": {"mimeType": "multipart/mixed", "parts": parts}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/messages/msg-1/attachments/token-large"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": "bGFyZ2U"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/messages/msg-1/attachments/[0-9.]*$"))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                json!({"error": {"code": 400, "message": "Invalid attachment token"}}),
            ))
            .mount(&server)
            .await;
        let client = GmailClient::new(crate::auth::GmailAuth::for_test_token("synthetic-token"))
            .with_base_url(server.uri());
        (server, GmailProvider::new(AccountId::new(), client))
    }

    fn mixed_attachment_parts() -> serde_json::Value {
        json!([
            {"mimeType": "text/plain", "filename": "", "body": {"size": 2, "data": "aGk"}},
            {"mimeType": "multipart/related", "body": {"size": 0}, "parts": [
                {"mimeType": "image/png", "filename": "dot.png", "body": {"size": 3, "data": "ZG90"}}
            ]},
            {"mimeType": "application/pdf", "filename": "large.pdf",
             "body": {"size": 5, "attachmentId": "token-large"}},
            {"mimeType": "application/xml", "filename": "empty.xml", "body": {"size": 0}}
        ])
    }

    #[tokio::test]
    async fn every_attachment_found_in_a_message_can_be_downloaded() {
        let (_server, provider) = provider_for_message_with_parts(mixed_attachment_parts()).await;
        let synced = provider.fetch_message("msg-1").await.unwrap().unwrap();

        let mut downloaded = Vec::new();
        for attachment in &synced.body.attachments {
            let bytes = provider
                .fetch_attachment("msg-1", &attachment.provider_id)
                .await
                .unwrap();
            downloaded.push((attachment.filename.as_str(), bytes));
        }

        assert_eq!(
            downloaded,
            vec![
                ("dot.png", b"dot".to_vec()),
                ("large.pdf", b"large".to_vec()),
                ("empty.xml", Vec::new()),
            ]
        );
    }

    #[tokio::test]
    async fn an_attachment_stored_without_a_position_downloads_when_only_one_part_fits() {
        let (_server, provider) = provider_for_message_with_parts(json!([
            {"mimeType": "text/plain", "filename": "", "body": {"size": 2, "data": "aGk"}},
            {"mimeType": "image/png", "filename": "dot.png", "body": {"size": 3, "data": "ZG90"}},
            {"mimeType": "application/pdf", "filename": "large.pdf",
             "body": {"size": 5, "attachmentId": "token-large"}}
        ]))
        .await;

        assert_eq!(
            provider.fetch_attachment("msg-1", "").await.unwrap(),
            b"dot"
        );
    }

    #[tokio::test]
    async fn an_attachment_that_cannot_be_identified_is_not_found() {
        let (_server, provider) = provider_for_message_with_parts(mixed_attachment_parts()).await;

        for stored in ["", "0.9", "0.1.0.4", "1"] {
            let error = provider
                .fetch_attachment("msg-1", stored)
                .await
                .unwrap_err();
            assert!(matches!(error, MxrError::NotFound(_)), "{stored}: {error}");
        }
    }

    #[tokio::test]
    async fn a_part_with_a_size_but_no_content_is_an_error() {
        let (_server, provider) = provider_for_message_with_parts(json!([
            {"mimeType": "image/png", "filename": "dot.png", "body": {"size": 3}}
        ]))
        .await;

        assert!(matches!(
            provider.fetch_attachment("msg-1", "0.0").await,
            Err(MxrError::Provider(_))
        ));
    }

    #[tokio::test]
    async fn send_recovery_parent_lookup_cooldown_cannot_dispatch_an_unthreaded_reply() {
        use wiremock::{
            matchers::{method, path},
            Mock, MockServer, ResponseTemplate,
        };
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/messages"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "900")
                    .set_body_json(
                        json!({"error":{"code":429,"message":"User-rate limit exceeded"}}),
                    ),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/messages/send"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"must-not-send"})))
            .expect(0)
            .mount(&server)
            .await;
        let client = GmailClient::new(crate::auth::GmailAuth::for_test_token("synthetic-token"))
            .with_base_url(server.uri());
        let provider = GmailProvider::new(AccountId::new(), client);
        let failure = provider
            .send_classified(
                &reply_draft("<parent@example.test>", None),
                &Address {
                    name: None,
                    email: "me@example.test".into(),
                },
                "<approved@example.test>",
            )
            .await
            .unwrap_err();
        assert!(
            matches!(
                failure,
                mxr_core::SendFailure::NotSubmitted {
                    phase: mxr_core::SendSubmissionPhase::ThreadResolution,
                    retry_after_secs: Some(900),
                    ..
                }
            ),
            "{failure:?}"
        );
    }

    #[async_trait]
    impl GmailApi for MockGmailApi {
        async fn list_messages(
            &self,
            query: Option<&str>,
            page_token: Option<&str>,
            _max_results: u32,
        ) -> Result<GmailListResponse, GmailError> {
            self.list_queries
                .lock()
                .unwrap()
                .push(query.map(str::to_string));
            if let Some(parent) = query.and_then(|q| q.strip_prefix("rfc822msgid:")) {
                let hit = self
                    .messages
                    .values()
                    .find(|message| {
                        gmail_header(message, "Message-ID")
                            .is_some_and(|value| send::normalize_message_id(value) == parent)
                    })
                    .map(|message| GmailMessageRef {
                        id: message.id.clone(),
                        thread_id: message.thread_id.clone(),
                    });
                return Ok(GmailListResponse {
                    messages: hit.map(|hit| vec![hit]),
                    next_page_token: None,
                    result_size_estimate: None,
                });
            }
            Ok(match page_token {
                Some("page-2") => GmailListResponse {
                    messages: Some(vec![GmailMessageRef {
                        id: "msg-backfill".into(),
                        thread_id: "thread-backfill".into(),
                    }]),
                    next_page_token: None,
                    result_size_estimate: Some(3),
                },
                _ => GmailListResponse {
                    messages: Some(vec![
                        GmailMessageRef {
                            id: "msg-1".into(),
                            thread_id: "thread-1".into(),
                        },
                        GmailMessageRef {
                            id: "msg-attach".into(),
                            thread_id: "thread-attach".into(),
                        },
                    ]),
                    next_page_token: Some("page-2".into()),
                    result_size_estimate: Some(3),
                },
            })
        }

        async fn get_message(
            &self,
            message_id: &str,
            _format: MessageFormat,
        ) -> Result<GmailMessage, GmailError> {
            self.messages
                .get(message_id)
                .cloned()
                .ok_or_else(|| GmailError::NotFound(message_id.to_string()))
        }

        async fn batch_get_messages(
            &self,
            message_ids: &[String],
            _format: MessageFormat,
        ) -> Result<Vec<GmailMessage>, GmailError> {
            Ok(message_ids
                .iter()
                .filter_map(|id| self.messages.get(id).cloned())
                .collect())
        }

        async fn list_history(
            &self,
            _start_history_id: u64,
            _page_token: Option<&str>,
        ) -> Result<GmailHistoryResponse, GmailError> {
            if self.stale_history {
                return Err(GmailError::NotFound(
                    json!({
                        "error": {
                            "code": 404,
                            "message": "Requested entity was not found.",
                            "errors": [
                                {
                                    "message": "Requested entity was not found.",
                                    "domain": "global",
                                    "reason": "notFound"
                                }
                            ],
                            "status": "NOT_FOUND"
                        }
                    })
                    .to_string(),
                ));
            }

            Ok(GmailHistoryResponse {
                history: Some(vec![GmailHistoryRecord {
                    id: "23".into(),
                    messages: None,
                    messages_added: Some(vec![GmailHistoryMessageAdded {
                        message: GmailMessageRef {
                            id: "msg-3".into(),
                            thread_id: "thread-3".into(),
                        },
                    }]),
                    messages_deleted: Some(vec![GmailHistoryMessageDeleted {
                        message: GmailMessageRef {
                            id: "msg-1".into(),
                            thread_id: "thread-1".into(),
                        },
                    }]),
                    labels_added: Some(vec![GmailHistoryLabelAdded {
                        message: GmailMessageRef {
                            id: "msg-attach".into(),
                            thread_id: "thread-attach".into(),
                        },
                        label_ids: Some(vec!["STARRED".into()]),
                    }]),
                    labels_removed: None,
                }]),
                next_page_token: None,
                history_id: Some("23".into()),
            })
        }

        async fn modify_message(
            &self,
            message_id: &str,
            _add_labels: &[&str],
            _remove_labels: &[&str],
        ) -> Result<(), GmailError> {
            if self.refuses.lock().unwrap().as_deref() == Some(message_id) {
                return Err(GmailError::Api {
                    status: 400,
                    body: "Invalid id value".into(),
                });
            }
            self.modified.lock().unwrap().push(message_id.to_string());
            Ok(())
        }

        async fn batch_modify_messages(
            &self,
            message_ids: &[String],
            _add_labels: &[&str],
            _remove_labels: &[&str],
        ) -> Result<(), GmailError> {
            self.batches.lock().unwrap().push(message_ids.to_vec());
            self.batch_failure
                .lock()
                .unwrap()
                .take()
                .map_or(Ok(()), Err)
        }

        async fn trash_message(&self, message_id: &str) -> Result<(), GmailError> {
            self.modified
                .lock()
                .unwrap()
                .push(format!("trash:{message_id}"));
            Ok(())
        }

        async fn send_message(
            &self,
            _raw_base64url: &str,
            thread_id: Option<&str>,
        ) -> Result<serde_json::Value, GmailError> {
            self.record_thread_id(thread_id);
            Ok(json!({"id": "sent-1"}))
        }

        async fn get_attachment(
            &self,
            _message_id: &str,
            attachment_id: &str,
        ) -> Result<Vec<u8>, GmailError> {
            if attachment_id == "att-cal" {
                return Ok(SAMPLE_INVITE_ICS.as_bytes().to_vec());
            }
            Ok(b"Hello".to_vec())
        }

        async fn create_draft(
            &self,
            _raw_base64url: &str,
            thread_id: Option<&str>,
        ) -> Result<String, GmailError> {
            self.record_thread_id(thread_id);
            self.drafts.lock().unwrap().insert(
                "draft-1".into(),
                mxr_core::ServerDraftSnapshot {
                    revision: "message-1".into(),
                    raw_rfc822: b"From: sender@example.com\r\nSubject: Draft\r\n\r\nBody".to_vec(),
                },
            );
            Ok("draft-1".into())
        }

        async fn update_draft(
            &self,
            _draft_id: &str,
            _raw_base64url: &str,
            thread_id: Option<&str>,
        ) -> Result<(), GmailError> {
            self.record_thread_id(thread_id);
            Ok(())
        }

        async fn fetch_draft(
            &self,
            draft_id: &str,
        ) -> Result<Option<mxr_core::ServerDraftSnapshot>, GmailError> {
            Ok(self.drafts.lock().unwrap().get(draft_id).cloned())
        }

        async fn delete_draft(&self, draft_id: &str) -> Result<(), GmailError> {
            self.drafts.lock().unwrap().remove(draft_id);
            Ok(())
        }

        async fn list_labels(&self) -> Result<GmailLabelsResponse, GmailError> {
            Ok(GmailLabelsResponse {
                labels: Some(self.labels.clone()),
            })
        }

        async fn create_label(
            &self,
            name: &str,
            color: Option<&str>,
        ) -> Result<GmailLabel, GmailError> {
            Ok(GmailLabel {
                id: "Label_2".into(),
                name: name.into(),
                label_type: Some("user".into()),
                messages_total: Some(0),
                messages_unread: Some(0),
                color: color.map(|color| GmailLabelColor {
                    text_color: Some("#000000".into()),
                    background_color: Some(color.into()),
                }),
            })
        }

        async fn rename_label(
            &self,
            label_id: &str,
            new_name: &str,
        ) -> Result<GmailLabel, GmailError> {
            Ok(GmailLabel {
                id: label_id.into(),
                name: new_name.into(),
                label_type: Some("user".into()),
                messages_total: Some(0),
                messages_unread: Some(0),
                color: None,
            })
        }

        async fn delete_label(&self, _label_id: &str) -> Result<(), GmailError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn raw_receiver_verification_ignores_unsigned_api_dates_and_copies() {
        use base64::Engine;
        use mxr_mail_parse::receiver_arc::{
            test_fixtures::{fixture, SIGNED},
            ReceiverVerifier,
        };
        let (raw, dns) = fixture("google.com", "stripe.com", &SIGNED, false).await;
        let message: GmailMessage = serde_json::from_value(serde_json::json!({
            "id":"signed-raw", "threadId":"signed-thread", "internalDate":"1", "sizeEstimate":raw.len(),
            "raw":base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw),
            "labelIds":["INBOX","UNREAD"],
            "payload":{"mimeType":"text/plain", "headers":[
                {"name":"From","value":"notifications@stripe.com"},
                {"name":"Subject","value":"Your payment of $20.00 failed"},
                {"name":"ARC-Seal","value":"metadata is not the verdict"}
            ]}
        })).expect("synthetic Gmail response");
        let mut provider = GmailProvider::with_api(
            AccountId::new(),
            Box::new(BulkSyncGmailApi {
                messages: vec![message.clone()],
            }),
        );
        provider.receiver_verifier = ReceiverVerifier::for_test(dns);
        let result = provider
            .parse_synced_messages(vec![message.clone()])
            .await
            .expect("parse");
        assert!(
            matches!(result[0].arrival.sender, mxr_core::SenderCheck::Verified { ref host } if host == "stripe.com")
        );
        assert!(
            result[0]
                .arrival
                .received_at
                .expect("signed handling time")
                .timestamp()
                > 1
        );
        let mut copied = message;
        copied.internal_date = Some("4102444800000".into());
        let copy = provider
            .parse_synced_messages(vec![copied])
            .await
            .expect("copy");
        assert_eq!(result[0].arrival, copy[0].arrival);
    }

    fn gmail_provider() -> GmailProvider {
        gmail_provider_with_stale_history(false)
    }

    fn gmail_header<'a>(message: &'a GmailMessage, name: &str) -> Option<&'a str> {
        message
            .payload
            .as_ref()?
            .headers
            .as_ref()?
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .map(|header| header.value.as_str())
    }

    fn gmail_provider_with_stale_history(stale_history: bool) -> GmailProvider {
        GmailProvider::with_api(AccountId::new(), Box::new(mock_api(stale_history)))
    }

    fn mock_api(stale_history: bool) -> MockGmailApi {
        let mut messages = HashMap::new();
        for message in [
            serde_json::from_value::<GmailMessage>(gmail_message("msg-1", "thread-1", "Welcome"))
                .unwrap(),
            serde_json::from_value::<GmailMessage>(gmail_attachment_message()).unwrap(),
            serde_json::from_value::<GmailMessage>(gmail_message(
                "msg-3",
                "thread-3",
                "Delta message",
            ))
            .unwrap(),
            serde_json::from_value::<GmailMessage>(gmail_message(
                "msg-backfill",
                "thread-backfill",
                "Backfill message",
            ))
            .unwrap(),
            serde_json::from_value::<GmailMessage>(gmail_calendar_attachment_message()).unwrap(),
        ] {
            messages.insert(message.id.clone(), message);
        }

        MockGmailApi {
            messages,
            labels: vec![
                GmailLabel {
                    id: "INBOX".into(),
                    name: "INBOX".into(),
                    label_type: Some("system".into()),
                    messages_total: Some(2),
                    messages_unread: Some(1),
                    color: None,
                },
                GmailLabel {
                    id: "Label_1".into(),
                    name: "Projects".into(),
                    label_type: Some("user".into()),
                    messages_total: Some(1),
                    messages_unread: Some(0),
                    color: None,
                },
            ],
            modified: Mutex::new(Vec::new()),
            batches: Arc::default(),
            batch_failure: Mutex::new(None),
            refuses: Mutex::new(None),
            drafts: Mutex::new(HashMap::new()),
            stale_history,
            list_queries: Arc::default(),
            thread_ids: Arc::default(),
        }
    }

    fn gmail_message(id: &str, thread_id: &str, subject: &str) -> serde_json::Value {
        json!({
            "id": id,
            "threadId": thread_id,
            "labelIds": ["INBOX"],
            "snippet": format!("Snippet for {subject}"),
            "historyId": "22",
            "internalDate": "1710495000000",
            "sizeEstimate": 1024,
            "payload": {
                "mimeType": "multipart/mixed",
                "headers": [
                    {"name": "From", "value": "Alice Example <alice@example.com>"},
                    {"name": "To", "value": "Bob Example <bob@example.com>"},
                    {"name": "Subject", "value": subject},
                    {"name": "Date", "value": "Fri, 15 Mar 2024 09:30:00 +0000"},
                    {"name": "Message-ID", "value": format!("<{id}@example.com>")}
                ],
                "parts": [
                    {
                        "mimeType": "text/plain",
                        "body": {"size": 12, "data": "SGVsbG8gd29ybGQ"}
                    },
                    {
                        "mimeType": "text/html",
                        "body": {"size": 33, "data": "PHA-SGVsbG8gd29ybGQ8L3A-"}
                    }
                ]
            }
        })
    }

    fn gmail_attachment_message() -> serde_json::Value {
        json!({
            "id": "msg-attach",
            "threadId": "thread-attach",
            "labelIds": ["INBOX", "UNREAD"],
            "snippet": "Attachment snippet",
            "historyId": "21",
            "internalDate": "1710495000000",
            "sizeEstimate": 2048,
            "payload": {
                "mimeType": "multipart/mixed",
                "headers": [
                    {"name": "From", "value": "Calendar Bot <calendar@example.com>"},
                    {"name": "To", "value": "Bob Example <bob@example.com>"},
                    {"name": "Subject", "value": "Calendar invite"},
                    {"name": "Date", "value": "Fri, 15 Mar 2024 09:30:00 +0000"},
                    {"name": "Message-ID", "value": "<msg-attach@example.com>"},
                    {"name": "List-Unsubscribe", "value": "<https://example.com/unsubscribe>"},
                    {"name": "Authentication-Results", "value": "mx.example.net; dkim=pass"},
                    {"name": "Content-Language", "value": "en"}
                ],
                "parts": [
                    {
                        "mimeType": "text/plain",
                        "body": {"size": 16, "data": "QXR0YWNobWVudCBib2R5"}
                    },
                    {
                        "mimeType": "application/pdf",
                        "filename": "report.pdf",
                        "body": {"attachmentId": "att-1", "size": 5}
                    }
                ]
            }
        })
    }

    const SAMPLE_INVITE_ICS: &str = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Google Inc//Google Calendar 70.9054//EN\r\n\
METHOD:REQUEST\r\n\
BEGIN:VEVENT\r\n\
UID:cal-attach-uid@google.com\r\n\
SUMMARY:Attachment-only invite\r\n\
DTSTART:20260525T144500Z\r\n\
DTEND:20260525T151500Z\r\n\
ORGANIZER;CN=Bhekani:mailto:hello@faithbench.com\r\n\
ATTENDEE;CN=Bob;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:bob@example.com\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    /// A Google-style invite whose iCalendar payload is delivered only as a
    /// `text/calendar` attachment, with no inline `text/calendar` part. The
    /// attachment bytes live behind `attachmentId`, mirroring Gmail's API.
    fn gmail_calendar_attachment_message() -> serde_json::Value {
        json!({
            "id": "msg-cal-attach",
            "threadId": "thread-cal-attach",
            "labelIds": ["INBOX", "UNREAD"],
            "snippet": "Invitation: Attachment-only invite",
            "historyId": "24",
            "internalDate": "1779700625000",
            "sizeEstimate": 2048,
            "payload": {
                "mimeType": "multipart/mixed",
                "headers": [
                    {"name": "From", "value": "Bhekani <hello@faithbench.com>"},
                    {"name": "To", "value": "Bob Example <bob@example.com>"},
                    {"name": "Subject", "value": "Invitation: Attachment-only invite"},
                    {"name": "Date", "value": "Mon, 25 May 2026 09:17:05 +0000"},
                    {"name": "Message-ID", "value": "<calendar-attach@google.com>"}
                ],
                "parts": [
                    {
                        "mimeType": "text/plain",
                        "body": {"size": 16, "data": "QXR0YWNobWVudCBib2R5"}
                    },
                    {
                        "mimeType": "text/calendar",
                        "filename": "invite.ics",
                        "body": {"attachmentId": "att-cal", "size": 256}
                    }
                ]
            }
        })
    }

    struct BulkSyncGmailApi {
        messages: Vec<GmailMessage>,
    }

    #[async_trait]
    impl GmailApi for BulkSyncGmailApi {
        async fn list_messages(
            &self,
            _query: Option<&str>,
            _page_token: Option<&str>,
            _max_results: u32,
        ) -> Result<GmailListResponse, GmailError> {
            Ok(GmailListResponse {
                messages: Some(
                    self.messages
                        .iter()
                        .map(|message| GmailMessageRef {
                            id: message.id.clone(),
                            thread_id: message.thread_id.clone(),
                        })
                        .collect(),
                ),
                next_page_token: None,
                result_size_estimate: Some(self.messages.len() as u64),
            })
        }

        async fn get_message(
            &self,
            message_id: &str,
            _format: MessageFormat,
        ) -> Result<GmailMessage, GmailError> {
            self.messages
                .iter()
                .find(|message| message.id == message_id)
                .cloned()
                .ok_or_else(|| GmailError::NotFound(message_id.to_string()))
        }

        async fn batch_get_messages(
            &self,
            message_ids: &[String],
            _format: MessageFormat,
        ) -> Result<Vec<GmailMessage>, GmailError> {
            Ok(self
                .messages
                .iter()
                .filter(|message| message_ids.iter().any(|id| id == &message.id))
                .cloned()
                .collect())
        }

        async fn list_history(
            &self,
            _start_history_id: u64,
            _page_token: Option<&str>,
        ) -> Result<GmailHistoryResponse, GmailError> {
            unreachable!("history is not used in initial sync fan-out test")
        }

        async fn modify_message(
            &self,
            _message_id: &str,
            _add_labels: &[&str],
            _remove_labels: &[&str],
        ) -> Result<(), GmailError> {
            unreachable!("modify is not used in initial sync fan-out test")
        }

        async fn batch_modify_messages(
            &self,
            _message_ids: &[String],
            _add_labels: &[&str],
            _remove_labels: &[&str],
        ) -> Result<(), GmailError> {
            unreachable!("batch modify is not used in initial sync fan-out test")
        }

        async fn trash_message(&self, _message_id: &str) -> Result<(), GmailError> {
            unreachable!("trash is not used in initial sync fan-out test")
        }

        async fn send_message(
            &self,
            _raw_base64url: &str,
            _thread_id: Option<&str>,
        ) -> Result<serde_json::Value, GmailError> {
            unreachable!("send is not used in initial sync fan-out test")
        }

        async fn get_attachment(
            &self,
            _message_id: &str,
            _attachment_id: &str,
        ) -> Result<Vec<u8>, GmailError> {
            unreachable!("attachments are not used in initial sync fan-out test")
        }

        async fn create_draft(
            &self,
            _raw_base64url: &str,
            _thread_id: Option<&str>,
        ) -> Result<String, GmailError> {
            unreachable!("drafts are not used in initial sync fan-out test")
        }

        async fn update_draft(
            &self,
            _draft_id: &str,
            _raw_base64url: &str,
            _thread_id: Option<&str>,
        ) -> Result<(), GmailError> {
            unreachable!("drafts are not used in initial sync fan-out test")
        }

        async fn fetch_draft(
            &self,
            _draft_id: &str,
        ) -> Result<Option<mxr_core::ServerDraftSnapshot>, GmailError> {
            unreachable!("drafts are not used in initial sync fan-out test")
        }

        async fn delete_draft(&self, _draft_id: &str) -> Result<(), GmailError> {
            unreachable!("drafts are not used in initial sync fan-out test")
        }

        async fn list_labels(&self) -> Result<GmailLabelsResponse, GmailError> {
            unreachable!("labels are not used in initial sync fan-out test")
        }

        async fn create_label(
            &self,
            _name: &str,
            _color: Option<&str>,
        ) -> Result<GmailLabel, GmailError> {
            unreachable!("labels are not used in initial sync fan-out test")
        }

        async fn rename_label(
            &self,
            _label_id: &str,
            _new_name: &str,
        ) -> Result<GmailLabel, GmailError> {
            unreachable!("labels are not used in initial sync fan-out test")
        }

        async fn delete_label(&self, _label_id: &str) -> Result<(), GmailError> {
            unreachable!("labels are not used in initial sync fan-out test")
        }
    }

    fn batch_provider(
        failure: Option<GmailError>,
    ) -> (GmailProvider, Arc<Mutex<Vec<Vec<String>>>>) {
        let api = mock_api(false);
        *api.batch_failure.lock().unwrap() = failure;
        let batches = Arc::clone(&api.batches);
        (
            GmailProvider::with_api(AccountId::new(), Box::new(api)),
            batches,
        )
    }

    #[tokio::test]
    async fn grouped_label_change_sends_one_request_for_each_thousand_messages() {
        let (provider, batches) = batch_provider(None);
        let ids: Vec<String> = (0..1001).map(|n| format!("msg-{n}")).collect();

        let outcomes = provider
            .modify_labels_together("mutation", &ids, &[], &["INBOX".into()])
            .await;

        assert_eq!(outcomes.len(), ids.len());
        assert!(outcomes.iter().all(Result::is_ok));
        let batches = batches.lock().unwrap();
        assert_eq!(
            batches.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![1000, 1]
        );
        assert_eq!(batches.concat(), ids);
    }

    #[tokio::test]
    async fn grouped_label_change_is_refused_only_when_gmail_proves_it() {
        let ids = ["msg-1".to_string(), "msg-3".to_string()];
        let refused = GmailError::RateLimited {
            retry_after_secs: 30,
            detail: None,
        };
        let (provider, _) = batch_provider(Some(refused));
        let outcomes = provider
            .modify_labels_together("mutation", &ids, &[], &["INBOX".into()])
            .await;
        assert_eq!(outcomes.len(), 2);
        assert!(outcomes.iter().all(|outcome| matches!(
            outcome,
            Err(MutationFailure::NotAccepted(MxrError::RateLimited {
                retry_after_secs: 30,
                ..
            }))
        )));

        let unclear = GmailError::Api {
            status: 503,
            body: "backend error".into(),
        };
        let (provider, _) = batch_provider(Some(unclear));
        let outcomes = provider
            .modify_labels_together("mutation", &ids, &[], &["INBOX".into()])
            .await;
        assert_eq!(outcomes.len(), 2);
        assert!(outcomes
            .iter()
            .all(|outcome| matches!(outcome, Err(MutationFailure::Unknown(_)))));
    }

    #[tokio::test]
    async fn one_message_gmail_refuses_does_not_leave_its_whole_batch_unknown() {
        let api = mock_api(false);
        *api.batch_failure.lock().unwrap() = Some(GmailError::Api {
            status: 400,
            body: "Invalid id value".into(),
        });
        *api.refuses.lock().unwrap() = Some("msg-2".into());
        let provider = GmailProvider::with_api(AccountId::new(), Box::new(api));
        let ids: Vec<String> = (0..50).map(|n| format!("msg-{n}")).collect();

        let outcomes = provider
            .modify_labels_together("mutation", &ids, &[], &["INBOX".into()])
            .await;

        assert_eq!(outcomes.len(), ids.len());
        for (id, outcome) in ids.iter().zip(&outcomes) {
            if id == "msg-2" {
                assert!(
                    matches!(outcome, Err(MutationFailure::NotAccepted(_))),
                    "{outcome:?}"
                );
            } else {
                assert!(outcome.is_ok(), "{id}: {outcome:?}");
            }
        }
    }

    #[tokio::test]
    async fn gmail_delta_sync_tracks_history_changes() {
        let provider = gmail_provider();
        let batch = provider
            .sync_messages(&GmailCursor::delta(22).encode())
            .await
            .unwrap();

        assert_eq!(batch.deleted_provider_ids, vec!["msg-1"]);
        assert_eq!(batch.label_changes.len(), 1);
        assert_eq!(batch.upserted.len(), 1);
        assert_eq!(batch.upserted[0].envelope.provider_id, "msg-3");
        let next = GmailCursor::decode(&batch.next_cursor).unwrap().unwrap();
        let GmailCursor::V1(v) = next;
        assert_eq!(v.history_id, 23);
        assert!(v.page_token.is_none());
    }

    #[tokio::test]
    async fn gmail_delta_sync_surfaces_sync_cursor_expired_when_history_is_stale() {
        let provider = gmail_provider_with_stale_history(true);
        let err = provider
            .sync_messages(&GmailCursor::delta(27_672_073).encode())
            .await
            .expect_err("stale history cursor should surface SyncCursorExpired");

        let reason = match err {
            MxrError::SyncCursorExpired { reason } => reason,
            other => panic!("expected SyncCursorExpired, got {other:?}"),
        };
        assert!(
            reason.contains("27672073"),
            "reason should carry the expired history id: {reason}"
        );
    }

    #[tokio::test]
    async fn gmail_backfill_with_more_pages_surfaces_has_more() {
        let provider = gmail_provider();
        let cursor = GmailCursor::backfill(22, "page-1".into()).encode();

        let batch = provider.sync_messages(&cursor).await.unwrap();

        assert!(
            batch.has_more,
            "backfill with a non-terminal page should surface has_more = true"
        );
        let next = GmailCursor::decode(&batch.next_cursor).unwrap().unwrap();
        let GmailCursor::V1(v) = next;
        assert_eq!(v.page_token.as_deref(), Some("page-2"));
    }

    fn reply_draft(in_reply_to: &str, thread_id: Option<&str>) -> Draft {
        Draft {
            revision: Some(1),
            id: mxr_core::DraftId::new(),
            account_id: AccountId::new(),
            from: None,
            intent: mxr_core::DraftIntent::Reply,
            reply_headers: Some(mxr_core::ReplyHeaders {
                in_reply_to: in_reply_to.to_string(),
                references: vec![in_reply_to.to_string()],
                thread_id: thread_id.map(str::to_string),
            }),
            to: vec![Address {
                name: Some("Alice".into()),
                email: "alice@example.com".into(),
            }],
            cc: vec![],
            bcc: vec![],
            subject: "Re: Welcome".into(),
            content: mxr_core::DraftContent::markdown("Thanks!"),
            managed_attachments: None,
            attachments: vec![],
            inline_assets: Vec::new(),
            inline_calendar_reply: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    fn sender() -> Address {
        Address {
            name: Some("Me".into()),
            email: "me@example.com".into(),
        }
    }

    type Recorded = Arc<Mutex<Vec<Option<String>>>>;

    fn threading_provider() -> (GmailProvider, Recorded, Recorded) {
        let api = mock_api(false);
        let queries = Arc::clone(&api.list_queries);
        let thread_ids = Arc::clone(&api.thread_ids);
        (
            GmailProvider::with_api(AccountId::new(), Box::new(api)),
            queries,
            thread_ids,
        )
    }

    fn rfc822msgid_lookups(queries: &Recorded) -> Vec<String> {
        queries
            .lock()
            .unwrap()
            .iter()
            .flatten()
            .filter(|query| query.starts_with("rfc822msgid:"))
            .cloned()
            .collect()
    }

    #[tokio::test]
    async fn save_draft_resolves_the_parent_thread_from_in_reply_to() {
        let (provider, queries, thread_ids) = threading_provider();
        let draft = reply_draft("<msg-1@example.com>", None);

        let draft_id = provider.save_draft(&draft, &sender()).await.unwrap();

        assert_eq!(draft_id.as_deref(), Some("draft-1"));
        assert_eq!(
            rfc822msgid_lookups(&queries),
            vec!["rfc822msgid:msg-1@example.com".to_string()],
            "the parent is looked up once by its Message-ID, without angle brackets"
        );
        assert_eq!(
            *thread_ids.lock().unwrap(),
            vec![Some("thread-1".to_string())],
            "drafts.create carries the parent's threadId"
        );
    }

    #[tokio::test]
    async fn an_unknown_parent_still_pushes_and_sends_unthreaded() {
        let (provider, queries, thread_ids) = threading_provider();
        let draft = reply_draft("<gone@example.com>", None);

        let draft_id = provider.save_draft(&draft, &sender()).await.unwrap();
        provider
            .update_draft("draft-1", &draft, &sender())
            .await
            .unwrap();
        let receipt = provider
            .send(&draft, &sender(), "<new@example.com>")
            .await
            .unwrap();

        assert_eq!(draft_id.as_deref(), Some("draft-1"));
        assert_eq!(receipt.provider_message_id.as_deref(), Some("sent-1"));
        assert_eq!(rfc822msgid_lookups(&queries).len(), 3);
        assert_eq!(
            *thread_ids.lock().unwrap(),
            vec![None, None, None],
            "a miss never blocks the operation; it just goes out unthreaded"
        );
    }

    #[tokio::test]
    async fn gmail_provider_passes_sync_and_send_conformance() {
        let provider = gmail_provider();
        mxr_provider_fake::conformance::run_sync_conformance(&provider).await;
        mxr_provider_fake::conformance::run_send_conformance(&provider).await;
    }
}

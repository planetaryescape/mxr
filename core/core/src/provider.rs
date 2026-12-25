use crate::error::MxrError;
use crate::id::AccountId;
use crate::types::*;
use async_trait::async_trait;

pub type Result<T> = std::result::Result<T, MxrError>;

#[async_trait]
pub trait MailSyncProvider: Send + Sync {
    fn name(&self) -> &str;
    fn account_id(&self) -> &AccountId;
    fn capabilities(&self) -> SyncCapabilities;

    fn mutates_labels_in_place(&self) -> bool {
        self.capabilities().mutate.labels
    }

    fn exclusive_session(&self) -> bool {
        false
    }

    /// Render an opaque cursor as a one-line human-readable string for
    /// daemon logs, `mxr doctor` output, and the status surface clients
    /// see. Adapters that own a structured private cursor (Gmail
    /// history_id, IMAP UIDVALIDITY+mailboxes, …) should decode and
    /// summarise it; the default impl reports the byte length.
    ///
    /// Contract: one short line, ideally < 80 chars.
    fn describe_cursor(&self, cursor: &SyncCursor) -> String {
        if cursor.is_empty() {
            "initial".to_string()
        } else {
            format!("opaque len={}", cursor.as_bytes().len())
        }
    }

    /// True iff this cursor represents the middle of a multi-page
    /// initial backfill — the daemon uses this to defer relationship
    /// indexing, skip label re-sync, and shorten its requeue interval
    /// while a provider walks the archive. Default `false` is correct
    /// for any adapter that completes initial sync in one shot.
    fn is_backfill_cursor(&self, _cursor: &SyncCursor) -> bool {
        false
    }

    /// Hex SHA-256 of the leaf certificate the server presents, read without
    /// authenticating (so no credentials are sent) and whether or not it is
    /// trusted, so a user can pin it. `None` when the provider has no such
    /// certificate to report (the default) or the connection is unencrypted.
    async fn server_certificate_sha256(&self) -> Result<Option<String>> {
        Ok(None)
    }

    async fn authenticate(&mut self) -> Result<()>;
    async fn refresh_auth(&mut self) -> Result<()>;

    async fn sync_labels(&self) -> Result<Vec<Label>>;
    async fn sync_messages(&self, cursor: &SyncCursor) -> Result<SyncBatch>;

    async fn fetch_message(&self, _provider_message_id: &str) -> Result<Option<SyncedMessage>> {
        Ok(None)
    }

    async fn fetch_attachment(
        &self,
        provider_message_id: &str,
        provider_attachment_id: &str,
    ) -> Result<Vec<u8>>;

    /// Apply a mutation against the provider.
    ///
    /// Callers supply a stable `mutation_id` (UUIDv7) so the daemon's
    /// `mutation_dedup_log` (24h window) can skip a duplicate apply
    /// on retry. Adapters are free to ignore `mutation_id` — the
    /// authoritative dedup happens in the daemon's store.
    ///
    /// For providers with `capabilities().mutate.labels == true`,
    /// `Mutation::ModifyLabels` is stable multi-assign label semantics.
    /// For folder-based providers (`mutate.labels == false`), the same
    /// request may map to move or copy semantics instead.
    async fn apply_mutation(&self, mutation_id: &str, mutation: &Mutation) -> Result<()>;

    /// Apply a mutation decided earlier, when the mailbox may have changed
    /// since. An adapter whose message ids can be given to another message
    /// (an IMAP UID after its mailbox is renumbered) must check, in the
    /// session that applies the change, that the id still names `message`,
    /// and answer `Conflict` with nothing changed when it does not.
    async fn apply_mutation_to(
        &self,
        mutation_id: &str,
        message: &Envelope,
        mutation: &Mutation,
    ) -> Result<()> {
        let _ = message;
        self.apply_mutation(mutation_id, mutation).await
    }

    /// Only adapters with proof of non-acceptance may classify a mutation as rejected.
    async fn apply_mutation_classified(
        &self,
        mutation_id: &str,
        mutation: &Mutation,
    ) -> std::result::Result<(), MutationFailure> {
        self.apply_mutation(mutation_id, mutation)
            .await
            .map_err(MutationFailure::Unknown)
    }

    /// The most messages [`Self::modify_labels_together`] takes in one
    /// provider call. 1 means the provider has no grouped call.
    fn label_group_limit(&self) -> usize {
        1
    }

    /// Apply one label change to many messages. Answers one outcome per id, in
    /// the order given. As in [`Self::apply_mutation_classified`], only proof
    /// of non-acceptance may answer `NotAccepted`.
    ///
    /// Read, starred, trash and spam travel here as labels too, so a provider
    /// with a grouped call must take the references `UNREAD`, `STARRED`,
    /// `TRASH`, `SPAM` and `INBOX`.
    async fn modify_labels_together(
        &self,
        mutation_id: &str,
        provider_message_ids: &[String],
        add: &[String],
        remove: &[String],
    ) -> Vec<std::result::Result<(), MutationFailure>> {
        let mut outcomes = Vec::with_capacity(provider_message_ids.len());
        for provider_message_id in provider_message_ids {
            let mutation = Mutation::ModifyLabels {
                provider_message_id: provider_message_id.clone(),
                add: add.to_vec(),
                remove: remove.to_vec(),
            };
            outcomes.push(self.apply_mutation_classified(mutation_id, &mutation).await);
        }
        outcomes
    }

    async fn create_label(&self, _name: &str, _color: Option<&str>) -> Result<Label> {
        Err(MxrError::Provider(
            "Label creation not supported".to_string(),
        ))
    }

    async fn rename_label(&self, _provider_label_id: &str, _new_name: &str) -> Result<Label> {
        Err(MxrError::Provider("Label rename not supported".to_string()))
    }

    async fn delete_label(&self, _provider_label_id: &str) -> Result<()> {
        Err(MxrError::Provider(
            "Label deletion not supported".to_string(),
        ))
    }

    async fn search_remote(&self, _query: &str) -> Result<Vec<String>> {
        Err(MxrError::Provider(
            "Server-side search not supported".into(),
        ))
    }

    /// Phase 3.1: open an IDLE-style watcher that emits a notification
    /// whenever the server pushes an EXISTS / EXPUNGE / equivalent
    /// "something changed" event on the watched folder (default: INBOX).
    ///
    /// Default impl returns `Ok(None)`, signalling the daemon should
    /// fall back to its periodic poll loop. Providers that want push
    /// freshness override this. The watcher owns its own connection;
    /// the regular sync session is not interrupted.
    async fn idle_watch(&self) -> Result<Option<Box<dyn IdleWatcher>>> {
        Ok(None)
    }

    /// Append an already-rendered RFC822 message to the account's Sent folder.
    /// The send transport (SMTP) does not file Sent, so the daemon calls this
    /// after a successful send. Returns the new provider message id
    /// ("mailbox:uid") when the server reports it (UIDPLUS APPENDUID), else Ok(None).
    /// Default Ok(None): providers whose send already files Sent (Gmail) don't implement it.
    async fn append_sent(
        &self,
        _rfc822: &[u8],
        _internal_date: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<String>> {
        Ok(None)
    }

    fn supports_mailbox_drafts(&self) -> bool {
        false
    }

    async fn resolve_mailbox_reply_thread_id(&self, _draft: &Draft) -> Result<Option<String>> {
        Ok(None)
    }

    async fn save_mailbox_draft(
        &self,
        _payload: &MailboxDraftPayload<'_>,
    ) -> Result<Option<ServerDraftLink>> {
        Ok(None)
    }

    async fn update_mailbox_draft(
        &self,
        _provider_draft_id: &str,
        _previous_revision: Option<&str>,
        _payload: &MailboxDraftPayload<'_>,
    ) -> Result<ServerDraftLink> {
        Err(MxrError::Provider(
            "Mailbox draft updates not supported by this provider".to_string(),
        ))
    }

    async fn fetch_mailbox_draft_revision(
        &self,
        provider_draft_id: &str,
    ) -> Result<Option<String>> {
        Ok(self
            .fetch_mailbox_draft(provider_draft_id)
            .await?
            .map(|snapshot| snapshot.revision))
    }

    async fn fetch_mailbox_draft(
        &self,
        _provider_draft_id: &str,
    ) -> Result<Option<ServerDraftSnapshot>> {
        Err(MxrError::Provider(
            "Mailbox draft retrieval not supported by this provider".to_string(),
        ))
    }

    async fn delete_mailbox_draft(&self, _provider_draft_id: &str) -> Result<()> {
        Err(MxrError::Provider(
            "Mailbox draft deletion not supported by this provider".to_string(),
        ))
    }

    async fn has_sent_message_id(&self, _message_id_header: &str) -> Result<bool> {
        Ok(false)
    }
}

/// Phase 3.1: a long-lived watcher returned by
/// `MailSyncProvider::idle_watch`. The daemon polls `next_event`
/// in a loop; each successful return triggers a delta sync for the
/// owning account. Errors signal a dropped connection — the daemon
/// reconnects with backoff.
#[async_trait]
pub trait IdleWatcher: Send + Sync {
    /// Wait for the next server-side change notification on the
    /// watched folder. Implementations should re-issue the protocol
    /// IDLE command before any vendor-specific timeout (~28 minutes
    /// for IMAP per RFC 2177) and return `Ok(())` on the next real
    /// event.
    async fn next_event(&mut self) -> Result<()>;
}

#[async_trait]
pub trait MailSendProvider: Send + Sync {
    fn name(&self) -> &str;

    /// Whether this provider can persist drafts in the provider mailbox.
    fn supports_server_drafts(&self) -> bool {
        false
    }

    async fn send(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> Result<SendReceipt>;

    /// Adapters override this only when they have evidence that submission
    /// did not happen. A generic provider error cannot establish safe retry.
    async fn send_classified(
        &self,
        draft: &Draft,
        from: &Address,
        rfc2822_message_id: &str,
    ) -> std::result::Result<SendReceipt, SendFailure> {
        self.send(draft, from, rfc2822_message_id)
            .await
            .map_err(SendFailure::Unknown)
    }

    /// Positive evidence of provider acceptance only. An empty search is not
    /// evidence of rejection and must never authorize resubmission.
    async fn reconcile_send(
        &self,
        _rfc2822_message_id: &str,
        _from: &Address,
    ) -> Result<Option<SendReceipt>> {
        Ok(None)
    }

    /// Recognize only an old, adapter-specific local cooldown diagnostic that
    /// proves dispatch never started. Generic rate limits/timeouts are not proof.
    fn legacy_cooldown_retry_after_secs(&self, _diagnostic: &str) -> Option<u64> {
        None
    }

    async fn send_calendar_reply(
        &self,
        _reply: &CalendarReplyMessage,
        _from: &Address,
        _rfc2822_message_id: &str,
    ) -> Result<SendReceipt> {
        Err(MxrError::Provider(
            "Calendar RSVP sending not supported by this provider".to_string(),
        ))
    }

    /// Provider-native thread id the given reply draft belongs on, when the
    /// provider threads drafts server-side (Gmail) and the parent can be found.
    /// The daemon caches a `Some` onto `reply_headers.thread_id` so later
    /// pushes and the send skip the lookup. `None` means "unknown", never
    /// "unthreaded": callers must not cache it.
    async fn resolve_reply_thread_id(&self, _draft: &Draft) -> Result<Option<String>> {
        Ok(None)
    }

    /// Save a draft to the mail server. Returns the server-side draft ID if supported.
    /// Default: returns Ok(None) (provider doesn't support server drafts).
    async fn save_draft(&self, _draft: &Draft, _from: &Address) -> Result<Option<String>> {
        Ok(None)
    }

    /// Replace an existing server-side draft while preserving its provider
    /// draft ID. Providers that support creating but not replacing drafts may
    /// keep the default error.
    async fn update_draft(
        &self,
        _provider_draft_id: &str,
        _draft: &Draft,
        _from: &Address,
    ) -> Result<()> {
        Err(MxrError::Provider(
            "Server-side draft updates not supported by this provider".to_string(),
        ))
    }

    /// Read the current revision without downloading draft contents when the
    /// provider supports metadata-only lookups. `Ok(None)` means the draft no
    /// longer exists; lookup failures must remain errors, never deletions.
    /// The fallback supports adapters that only expose full snapshots.
    async fn fetch_draft_revision(&self, provider_draft_id: &str) -> Result<Option<String>> {
        Ok(self
            .fetch_draft(provider_draft_id)
            .await?
            .map(|snapshot| snapshot.revision))
    }

    /// Fetch the provider's current raw MIME draft plus its revision marker.
    /// `Ok(None)` means the provider draft no longer exists.
    async fn fetch_draft(&self, _provider_draft_id: &str) -> Result<Option<ServerDraftSnapshot>> {
        Err(MxrError::Provider(
            "Server-side draft retrieval not supported by this provider".to_string(),
        ))
    }

    /// Permanently delete a linked server-side draft.
    async fn delete_draft(&self, _provider_draft_id: &str) -> Result<()> {
        Err(MxrError::Provider(
            "Server-side draft deletion not supported by this provider".to_string(),
        ))
    }
}

#[derive(Debug)]
pub enum SendFailure {
    NotAccepted(MxrError),
    Unknown(MxrError),
    NotSubmitted {
        phase: crate::SendSubmissionPhase,
        retry_after_secs: Option<u64>,
        error: MxrError,
    },
}

impl SendFailure {
    pub fn into_error(self) -> MxrError {
        match self {
            Self::NotAccepted(error) | Self::Unknown(error) | Self::NotSubmitted { error, .. } => {
                error
            }
        }
    }
}

#[derive(Debug)]
pub enum MutationFailure {
    NotAccepted(MxrError),
    Unknown(MxrError),
}

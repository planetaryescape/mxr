use crate::waiting::WaitingChanges;
use mail_threading::{thread_messages, Message as ThreadingMessage};
use mxr_core::id::*;
use mxr_core::types::*;
use mxr_core::{MailSyncProvider, MxrError};
use mxr_search::{SearchIndexEntry, SearchServiceHandle, SearchUpdateBatch};
use mxr_store::{DeletedMessages, ScreenerDisposition, Store, SyncUpsert};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

const LABEL_COUNT_LAND_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

pub struct SyncOutcome {
    pub synced_count: u32,
    pub upserted_message_ids: Vec<MessageId>,
    /// What this pass deleted because the provider deleted it. Everything
    /// outside SQLite and the lexical index that was built from those
    /// messages (semantic index, attachment files, contacts) is the caller's
    /// to clear.
    pub deleted: DeletedMessages,
    /// Provider truncated this batch and the next sync call will yield
    /// more data immediately. The daemon uses this to skip its normal
    /// sleep interval and re-poll right away.
    pub has_more: bool,
    /// Threads whose membership or metadata changed during this batch.
    /// Populated by the engine after envelope upsert and any rethread
    /// pass. Empty `Thread.message_ids` denotes a tombstoned thread
    /// (e.g. the loser side of a mail-threading merge).
    pub threads_changed: Vec<Thread>,
}

/// A milestone reached part-way through a sync pass.
///
/// The engine reports these so a caller can show movement during a long
/// backfill; it stays free of IPC and daemon types, and the daemon maps them
/// onto `AccountSyncStatus.progress` and `OperationProgress` events. Each
/// variant is a point the pass has actually reached, not an estimate, and
/// reporting one costs a function call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncProgress {
    /// The provider handed back a page, before any of it is stored.
    ///
    /// `remaining_estimate` is [`SyncBatch::remaining_estimate`]: how many
    /// messages this sync still has to deliver counting this page, or `None`
    /// when the provider cannot say. A caller that tracks a running total
    /// gets the denominator by adding it to what it has already stored.
    PageFetched {
        messages: u32,
        has_more: bool,
        remaining_estimate: Option<u32>,
    },
    /// The page's envelopes and bodies are committed to SQLite.
    PageStored { messages: u32 },
    /// The page is committed to the lexical index; the pass is wrapping up.
    PageIndexed { messages: u32 },
    /// The pass is starting over from an empty cursor — the label junction
    /// table was found empty and the account has to be re-paged to rebuild it.
    /// Everything reported for this pass so far describes rows the restart
    /// will report again, so a caller counting messages must discard it.
    Restarted,
}

/// Where a caller receives [`SyncProgress`] milestones.
///
/// `Send + Sync` because the sync future is spawned onto the runtime and holds
/// the sink across await points.
pub type ProgressSink<'a> = &'a (dyn Fn(SyncProgress) + Send + Sync);

fn ignore_progress(_: SyncProgress) {}

/// No-op lookup used when the engine is constructed without an explicit
/// address source. Reports `is_loaded=false` so direction stays `Unknown`
/// rather than being misclassified as inbound.
struct NoopAddressLookup;
impl AccountAddressLookup for NoopAddressLookup {
    fn is_account_address(&self, _account_id: &AccountId, _email: &str) -> bool {
        false
    }
    fn is_loaded(&self) -> bool {
        false
    }
}

pub struct SyncEngine {
    store: Arc<Store>,
    search: SearchServiceHandle,
    address_lookup: Arc<dyn AccountAddressLookup>,
    /// Per account, the change-feed sequence its label counts were last
    /// recounted from.
    label_counts_from: std::sync::Mutex<HashMap<AccountId, u64>>,
}

impl SyncEngine {
    pub fn new(store: Arc<Store>, search: SearchServiceHandle) -> Self {
        Self::with_address_lookup(store, search, Arc::new(NoopAddressLookup))
    }

    /// Construct a sync engine that classifies direction using the provided
    /// address lookup. Daemon code should use this constructor and supply
    /// an `InMemoryAccountAddressLookup` populated from the store.
    pub fn with_address_lookup(
        store: Arc<Store>,
        search: SearchServiceHandle,
        address_lookup: Arc<dyn AccountAddressLookup>,
    ) -> Self {
        Self {
            store,
            search,
            address_lookup,
            label_counts_from: std::sync::Mutex::new(HashMap::new()),
        }
    }

    /// Returns the direction for a message under [`MessageDirection::for_message`].
    /// The From counts only when it is an owned address of the *receiving*
    /// `account_id` — matching against another account's addresses would
    /// misclassify a genuine inbound message. Falls back to `Unknown` when the
    /// lookup hasn't been loaded yet — the doctor `--rebuild-analytics` command
    /// reclassifies.
    fn classify_direction(
        &self,
        account_id: &AccountId,
        from_email: &str,
        flags: MessageFlags,
    ) -> MessageDirection {
        if !self.address_lookup.is_loaded() {
            return MessageDirection::Unknown;
        }
        let from_owned = self
            .address_lookup
            .is_account_address(account_id, from_email);
        MessageDirection::for_message(from_owned, flags)
    }

    /// Recount an account's labels unless no counted write has landed since
    /// its last recount. Local flag changes, which no provider reports back,
    /// move the change feed too.
    pub async fn recount_labels_if_changed(&self, account_id: &AccountId) -> Result<(), MxrError> {
        let changes = self.store.label_inputs_landed(LABEL_COUNT_LAND_WAIT).await;
        let counted_from = self
            .label_counts_from
            .lock()
            .ok()
            .and_then(|seen| seen.get(account_id).copied());
        if changes.is_some() && changes == counted_from {
            return Ok(());
        }
        self.store
            .recalculate_label_counts(account_id)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;
        if let Ok(mut seen) = self.label_counts_from.lock() {
            match changes {
                Some(changes) => seen.insert(account_id.clone(), changes),
                None => seen.remove(account_id),
            };
        }
        Ok(())
    }

    /// Account labels keyed by provider id, read once per batch instead of
    /// once per message.
    async fn label_ids_by_provider_id(
        &self,
        account_id: &AccountId,
    ) -> Result<HashMap<String, LabelId>, MxrError> {
        let labels = self
            .store
            .list_labels_by_account(account_id)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;
        Ok(labels
            .into_iter()
            .map(|label| (label.provider_id, label.id))
            .collect())
    }

    /// The thread of each message in the batch that is already stored, for a
    /// provider without native thread ids. Such a provider gives every
    /// fetched message a new thread id, so a stored message fetched again
    /// after a flag or label change would leave the thread the rethread pass
    /// put it in, and that pass covers only the newest messages.
    async fn stored_threads(
        &self,
        provider: &dyn MailSyncProvider,
        account_id: &AccountId,
        upserted: &[SyncedMessage],
    ) -> Result<(HashMap<String, ThreadId>, HashMap<MessageId, ThreadId>), MxrError> {
        if provider.capabilities().sync.native_threading || upserted.is_empty() {
            return Ok((HashMap::new(), HashMap::new()));
        }
        let provider_ids: Vec<(&str, Option<&str>)> = upserted
            .iter()
            .map(|synced| {
                let envelope = &synced.envelope;
                (
                    envelope.provider_id.as_str(),
                    envelope.message_id_header.as_deref(),
                )
            })
            .collect();
        let message_ids: Vec<MessageId> = upserted
            .iter()
            .map(|synced| synced.envelope.id.clone())
            .collect();
        let by_provider_id = self
            .store
            .thread_ids_by_provider_id(account_id, &provider_ids)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;
        let by_message_id = self
            .store
            .thread_ids_by_message_ids(account_id, &message_ids)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;
        Ok((by_provider_id, by_message_id))
    }

    /// Whether the screener applies to this sender. Screening follows owned
    /// addresses only: a message from an owned address is never screened,
    /// whatever its SENT flag says. Until the address lookup is loaded nothing
    /// is screened, the same as before direction was known.
    fn screens_sender(&self, account_id: &AccountId, from_email: &str) -> bool {
        self.address_lookup.is_loaded()
            && !self
                .address_lookup
                .is_account_address(account_id, from_email)
    }

    /// Takes the envelope by value: sync routes a whole page at a time and
    /// a clone per message doubles the page's peak memory.
    async fn apply_screener_decision(
        &self,
        envelope: Envelope,
        screened: bool,
    ) -> Result<Envelope, MxrError> {
        if !screened {
            return Ok(envelope);
        }

        let Some(decision) = self
            .store
            .get_screener_decision(&envelope.account_id, &envelope.from.email)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?
        else {
            return Ok(envelope);
        };

        let mut routed = envelope;
        match decision.disposition {
            ScreenerDisposition::Deny => {
                routed.flags.insert(MessageFlags::READ);
                routed
                    .label_provider_ids
                    .retain(|label| !label.eq_ignore_ascii_case(system_labels::INBOX));
                add_unique_label(&mut routed.label_provider_ids, system_labels::TRASH);
                add_route_label(
                    &mut routed.label_provider_ids,
                    decision.route_label.as_deref(),
                );
            }
            ScreenerDisposition::Allow
            | ScreenerDisposition::Feed
            | ScreenerDisposition::PaperTrail => {
                add_route_label(
                    &mut routed.label_provider_ids,
                    decision.route_label.as_deref(),
                );
            }
            ScreenerDisposition::Unknown => {}
        }
        Ok(routed)
    }

    pub async fn persist_synced_message(&self, synced: &SyncedMessage) -> Result<(), MxrError> {
        let mut body = synced.body.clone();
        body.ensure_best_effort_readable();

        let direction = self.classify_direction(
            &synced.envelope.account_id,
            &synced.envelope.from.email,
            synced.envelope.flags,
        );
        let screened =
            self.screens_sender(&synced.envelope.account_id, &synced.envelope.from.email);
        let mut envelope = self
            .apply_screener_decision(synced.envelope.clone(), screened)
            .await?;

        let incoming_provider_id = envelope.provider_id.clone();
        let stored_id = self
            .store
            .upsert_envelope_with_direction(&envelope, direction)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;
        if stored_id != envelope.id {
            envelope.id = stored_id.clone();
            body.set_message_id(stored_id);
        }

        if synced.envelope.in_reply_to.is_some() {
            let resolved = self
                .store
                .try_create_reply_pair(&envelope)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            if !resolved {
                self.store
                    .enqueue_reply_pair_pending(&envelope)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
            }
        }

        let answered_ids = self
            .store
            .sync_answered_flags_for_batch(
                &envelope.account_id,
                std::slice::from_ref(&envelope),
                false,
            )
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;
        if answered_ids.contains(&envelope.id) {
            envelope.flags.insert(MessageFlags::ANSWERED);
        }
        let marks = self
            .store
            .search_reindex_marks(&answered_ids)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;

        self.store
            .insert_body(&body)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;

        let label_ids = if envelope.label_provider_ids.is_empty() {
            Vec::new()
        } else {
            self.store
                .find_labels_by_provider_ids(&envelope.account_id, &envelope.label_provider_ids)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?
        };
        let (_effective_labels, merged_label_provider_ids) = self
            .store
            .set_location_message_labels(
                &envelope.account_id,
                &incoming_provider_id,
                &envelope.id,
                &label_ids,
                EventSource::Sync,
            )
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;
        if !merged_label_provider_ids.is_empty() {
            envelope.label_provider_ids = merged_label_provider_ids;
        }
        if answered_ids.contains(&envelope.id) {
            if let Some(stored) = self
                .store
                .get_envelope(&envelope.id)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?
            {
                envelope = stored;
            }
        }

        let mut entries = vec![SearchIndexEntry {
            envelope: envelope.clone(),
            body: Some(body),
            reply_later: false,
        }];
        for answered_id in answered_ids {
            if answered_id == envelope.id {
                continue;
            }
            if let Some(parent_env) = self
                .store
                .get_envelope(&answered_id)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?
            {
                let parent_body = self
                    .store
                    .get_body(&answered_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
                let reply_later = self
                    .store
                    .is_reply_later(&answered_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
                entries.push(SearchIndexEntry {
                    envelope: parent_env,
                    body: parent_body,
                    reply_later,
                });
            }
        }

        self.search
            .apply_batch(SearchUpdateBatch {
                entries,
                removed_message_ids: Vec::new(),
            })
            .await?;

        if let Err(error) = self.store.clear_search_reindex_pending(&marks).await {
            tracing::warn!(
                error = %error,
                count = marks.len(),
                "failed to clear search_reindex_pending after indexing"
            );
        }

        Ok(())
    }

    pub async fn repair_body(
        &self,
        envelope: &Envelope,
        body: &MessageBody,
    ) -> Result<MessageBody, MxrError> {
        let mut normalized = body.clone();
        normalized.ensure_best_effort_readable();

        self.store
            .insert_body(&normalized)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;

        self.search
            .apply_batch(SearchUpdateBatch {
                entries: vec![SearchIndexEntry {
                    envelope: envelope.clone(),
                    body: Some(normalized.clone()),
                    reply_later: false,
                }],
                removed_message_ids: Vec::new(),
            })
            .await?;

        Ok(normalized)
    }

    pub async fn sync_account(&self, provider: &dyn MailSyncProvider) -> Result<u32, MxrError> {
        Ok(self.sync_account_with_outcome(provider).await?.synced_count)
    }

    pub async fn sync_account_with_outcome(
        &self,
        provider: &dyn MailSyncProvider,
    ) -> Result<SyncOutcome, MxrError> {
        self.sync_account_reporting(provider, &ignore_progress)
            .await
    }

    /// Run one sync pass, reporting [`SyncProgress`] milestones to `progress`
    /// as it goes. A pass covers a single provider page; a backfill is many
    /// passes, and the caller accumulates across them.
    pub async fn sync_account_reporting(
        &self,
        provider: &dyn MailSyncProvider,
        progress: ProgressSink<'_>,
    ) -> Result<SyncOutcome, MxrError> {
        let account_id = provider.account_id();
        let mut recovered_expired_cursor = false;
        let mut touched_threads: HashSet<ThreadId> = HashSet::new();
        let mut deleted = DeletedMessages::default();
        tracing::debug!(account = %account_id, "sync_account_with_outcome: starting");

        loop {
            let cursor = self
                .store
                .get_sync_cursor(account_id)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?
                .unwrap_or_default();

            if !provider.is_backfill_cursor(&cursor) {
                let labels = provider.sync_labels().await?;
                tracing::debug!(count = labels.len(), "synced labels from provider");
                self.store
                    .upsert_labels(&labels)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
            }

            tracing::info!(cursor = ?cursor, "sync_account: dispatching with cursor");
            let mut batch = match provider.sync_messages(&cursor).await {
                Ok(batch) => batch,
                Err(MxrError::SyncCursorExpired { reason }) if !recovered_expired_cursor => {
                    tracing::warn!(
                        account = %account_id,
                        cursor = ?cursor,
                        reason = %reason,
                        "provider sync cursor expired; resetting to initial sync"
                    );
                    self.store
                        .set_sync_cursor(account_id, &SyncCursor::empty())
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?;
                    recovered_expired_cursor = true;
                    continue;
                }
                Err(error) => {
                    tracing::error!(
                        account = %account_id,
                        cursor = ?cursor,
                        error = %error,
                        "provider sync failed"
                    );
                    return Err(error);
                }
            };
            let synced_count = batch.upserted.len() as u32;
            let has_more = batch.has_more;
            progress(SyncProgress::PageFetched {
                messages: synced_count,
                has_more,
                remaining_estimate: batch.remaining_estimate,
            });
            let mut lexical_batch = SearchUpdateBatch::default();

            let label_ids_by_provider_id = if batch.upserted.is_empty() {
                HashMap::new()
            } else {
                self.label_ids_by_provider_id(account_id).await?
            };
            let live_arrivals = !cursor.is_empty()
                && !provider.is_backfill_cursor(&cursor)
                && self
                    .store
                    .initial_sync_done(account_id)
                    .await
                    .map_err(|error| MxrError::Store(error.to_string()))?;
            let (stored_threads_by_provider, stored_threads_by_id) = self
                .stored_threads(provider, account_id, &batch.upserted)
                .await?;
            let mut upserts = Vec::with_capacity(batch.upserted.len());
            for synced in std::mem::take(&mut batch.upserted) {
                let mut body = synced.body;
                let mut arrival = synced.arrival;
                arrival.is_live = live_arrivals;
                body.ensure_best_effort_readable();

                let direction = self.classify_direction(
                    &synced.envelope.account_id,
                    &synced.envelope.from.email,
                    synced.envelope.flags,
                );
                let screened =
                    self.screens_sender(&synced.envelope.account_id, &synced.envelope.from.email);
                let mut envelope = self
                    .apply_screener_decision(synced.envelope, screened)
                    .await?;
                if let Some(thread_id) = stored_threads_by_provider
                    .get(&envelope.provider_id)
                    .or_else(|| stored_threads_by_id.get(&envelope.id))
                {
                    envelope.thread_id = thread_id.clone();
                }

                let link_metrics = crate::links::body_link_metrics(&body);
                envelope.link_count = link_metrics.link_count;
                envelope.body_word_count = link_metrics.body_word_count;

                let mut label_ids: Vec<LabelId> = Vec::new();
                for provider_id in &envelope.label_provider_ids {
                    if let Some(label_id) = label_ids_by_provider_id.get(provider_id) {
                        if !label_ids.contains(label_id) {
                            label_ids.push(label_id.clone());
                        }
                    }
                }

                upserts.push(SyncUpsert {
                    envelope,
                    direction,
                    body,
                    label_ids,
                    arrival,
                });
            }

            let waiting = WaitingChanges::load(&self.store, provider).await?;
            let vacated_threads = self
                .store
                .apply_sync_upserts_with(&mut upserts, |stored_id, upsert| {
                    waiting.lay_over_message(stored_id, upsert, &label_ids_by_provider_id);
                })
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            touched_threads.extend(
                upserts
                    .iter()
                    .map(|upsert| upsert.envelope.thread_id.clone()),
            );
            touched_threads.extend(vacated_threads);
            progress(SyncProgress::PageStored {
                messages: synced_count,
            });

            let upserted_message_ids = upserts
                .iter()
                .map(|upsert| upsert.envelope.id.clone())
                .collect::<Vec<_>>();

            let mut extra_reindex_ids: HashSet<MessageId> = HashSet::new();
            for upsert in &upserts {
                if upsert.envelope.in_reply_to.is_none() {
                    continue;
                }
                let resolved = self
                    .store
                    .try_create_reply_pair(&upsert.envelope)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
                if !resolved {
                    self.store
                        .enqueue_reply_pair_pending(&upsert.envelope)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?;
                }
            }

            let batch_envelopes: Vec<Envelope> = upserts
                .iter()
                .map(|upsert| upsert.envelope.clone())
                .collect();
            let answered_ids = self
                .store
                .sync_answered_flags_for_batch(
                    account_id,
                    &batch_envelopes,
                    provider.capabilities().sync.native_threading,
                )
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            let answered_set: HashSet<MessageId> = answered_ids.into_iter().collect();
            let in_batch_ids: HashSet<MessageId> = upserted_message_ids.iter().cloned().collect();
            let answered_here: Vec<MessageId> =
                answered_set.intersection(&in_batch_ids).cloned().collect();
            let mut indexed_marks = self
                .store
                .search_reindex_marks(&answered_here)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            for upsert in &mut upserts {
                if answered_set.contains(&upsert.envelope.id) {
                    if let Some(stored) = self
                        .store
                        .get_envelope(&upsert.envelope.id)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?
                    {
                        upsert.envelope = stored;
                    }
                }
            }
            for answered_id in answered_set {
                if !in_batch_ids.contains(&answered_id) {
                    extra_reindex_ids.insert(answered_id);
                }
            }

            let reply_later_ids = self
                .store
                .reply_later_message_ids(&upserted_message_ids)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            for upsert in upserts {
                lexical_batch.entries.push(SearchIndexEntry {
                    reply_later: reply_later_ids.contains(&upsert.envelope.id),
                    envelope: upsert.envelope,
                    body: Some(upsert.body),
                });
            }

            if !batch.deleted_provider_ids.is_empty() {
                let batch_deleted = self
                    .store
                    .delete_messages_and_derived(account_id, &batch.deleted_provider_ids)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
                touched_threads.extend(batch_deleted.thread_ids.iter().cloned());
                touched_threads.extend(batch_deleted.retained_thread_ids.iter().cloned());
                for retained_id in &batch_deleted.retained_message_ids {
                    extra_reindex_ids.insert(retained_id.clone());
                }
                lexical_batch
                    .removed_message_ids
                    .extend(batch_deleted.message_ids.iter().cloned());
                deleted.message_ids.extend(batch_deleted.message_ids);
                deleted.thread_ids.extend(batch_deleted.thread_ids);
                deleted.counterparties.extend(batch_deleted.counterparties);
                deleted
                    .retained_message_ids
                    .extend(batch_deleted.retained_message_ids);
                deleted
                    .retained_thread_ids
                    .extend(batch_deleted.retained_thread_ids);
            }

            let extra_reindex_ids: Vec<MessageId> = extra_reindex_ids.into_iter().collect();
            indexed_marks.extend(
                self.store
                    .search_reindex_marks(&extra_reindex_ids)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?,
            );
            for reindex_id in extra_reindex_ids {
                if let Some(envelope) = self
                    .store
                    .get_envelope(&reindex_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?
                {
                    let body = self
                        .store
                        .get_body(&reindex_id)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?;
                    let reply_later = self
                        .store
                        .is_reply_later(&reindex_id)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?;
                    touched_threads.insert(envelope.thread_id.clone());
                    lexical_batch.entries.push(SearchIndexEntry {
                        envelope,
                        body,
                        reply_later,
                    });
                }
            }

            let waiting = WaitingChanges::load(&self.store, provider).await?;
            for change in std::mem::take(&mut batch.label_changes) {
                if let Some(message_id) = self
                    .store
                    .get_message_id_by_provider_id(account_id, &change.provider_message_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?
                {
                    let change = waiting.lay_over_labels(&message_id, change);
                    if !change.added_labels.is_empty() {
                        let add_ids = self
                            .store
                            .find_labels_by_provider_ids(account_id, &change.added_labels)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        for lid in &add_ids {
                            self.store
                                .add_message_label(&message_id, lid, EventSource::Sync)
                                .await
                                .map_err(|e| MxrError::Store(e.to_string()))?;
                        }
                    }
                    if !change.removed_labels.is_empty() {
                        let rm_ids = self
                            .store
                            .find_labels_by_provider_ids(account_id, &change.removed_labels)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        for lid in &rm_ids {
                            self.store
                                .remove_message_label(&message_id, lid, EventSource::Sync)
                                .await
                                .map_err(|e| MxrError::Store(e.to_string()))?;
                        }
                    }

                    self.apply_system_label_flag_change(&message_id, &change)
                        .await?;

                    if let Some(envelope) = self
                        .store
                        .get_envelope(&message_id)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?
                    {
                        let body = self
                            .store
                            .get_body(&message_id)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        let reply_later = self
                            .store
                            .is_reply_later(&message_id)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        lexical_batch.entries.push(SearchIndexEntry {
                            envelope,
                            body,
                            reply_later,
                        });
                    }
                }
            }

            let mut flag_marks = Vec::new();
            for update in &batch.flag_updates {
                let Some(message_id) = self
                    .store
                    .get_message_id_by_provider_id(account_id, &update.provider_message_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?
                else {
                    continue;
                };
                let Some(envelope) = self
                    .store
                    .get_envelope(&message_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?
                else {
                    continue;
                };

                let flags = waiting.lay_over_flags(&message_id, update.flags);
                let mut changed = false;
                if envelope.provider_id == update.provider_message_id {
                    let target_read = flags.contains(MessageFlags::READ);
                    if envelope.flags.contains(MessageFlags::READ) != target_read {
                        self.store
                            .set_read(&message_id, target_read, EventSource::Sync)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        changed = true;
                    }

                    let target_starred = flags.contains(MessageFlags::STARRED);
                    if envelope.flags.contains(MessageFlags::STARRED) != target_starred {
                        self.store
                            .set_starred(&message_id, target_starred, EventSource::Sync)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        changed = true;
                    }

                    let has_sent_reply = self
                        .store
                        .has_non_draft_sent_reply(&message_id)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?;
                    let target_wire_flags = if has_sent_reply {
                        flags | MessageFlags::ANSWERED
                    } else {
                        flags
                    };
                    let other_wire_mask = MessageFlags::ANSWERED | MessageFlags::DRAFT;
                    let wire_mask = MessageFlags::READ | MessageFlags::STARRED | other_wire_mask;
                    if (envelope.flags & other_wire_mask) != (target_wire_flags & other_wire_mask) {
                        let new_flags =
                            (envelope.flags & !wire_mask) | (target_wire_flags & wire_mask);
                        self.store
                            .update_flags(&message_id, new_flags, EventSource::Sync)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        changed = true;
                    }
                }

                let target_keywords: BTreeSet<String> = update.keywords.iter().cloned().collect();
                if envelope.keywords != target_keywords {
                    self.store
                        .set_message_keywords(&message_id, &target_keywords)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?;
                    changed = true;
                }

                if changed {
                    flag_marks.extend(
                        self.store
                            .mark_search_reindex_pending(std::slice::from_ref(&message_id))
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?,
                    );
                    if let Some(updated_envelope) = self
                        .store
                        .get_envelope(&message_id)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?
                    {
                        let body = self
                            .store
                            .get_body(&message_id)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        let reply_later = self
                            .store
                            .is_reply_later(&message_id)
                            .await
                            .map_err(|e| MxrError::Store(e.to_string()))?;
                        touched_threads.insert(updated_envelope.thread_id.clone());
                        lexical_batch.entries.push(SearchIndexEntry {
                            envelope: updated_envelope,
                            body,
                            reply_later,
                        });
                    }
                }
            }

            if !lexical_batch.entries.is_empty() || !lexical_batch.removed_message_ids.is_empty() {
                let lexical_queue_started = std::time::Instant::now();
                self.search.apply_batch(lexical_batch).await?;
                self.store
                    .clear_search_reindex_pending(&flag_marks)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
                tracing::trace!(
                    account = %account_id,
                    elapsed_ms = lexical_queue_started.elapsed().as_secs_f64() * 1000.0,
                    "lexical batch applied"
                );
            }
            if let Err(error) = self
                .store
                .clear_search_reindex_pending(&indexed_marks)
                .await
            {
                tracing::warn!(
                    account = %account_id,
                    error = %error,
                    count = indexed_marks.len(),
                    "failed to clear search_reindex_pending after indexing"
                );
            }
            progress(SyncProgress::PageIndexed {
                messages: synced_count,
            });

            self.recount_labels_if_changed(account_id).await?;

            if !provider.capabilities().sync.native_threading
                && (!upserted_message_ids.is_empty() || !deleted.message_ids.is_empty())
            {
                let rethread_touched = self.rethread_account(account_id).await?;
                touched_threads.extend(rethread_touched);
            }

            tracing::info!(next_cursor = ?batch.next_cursor, "sync_account: saving cursor");
            self.store
                .set_sync_cursor(account_id, &batch.next_cursor)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            if !batch.has_more {
                self.store
                    .mark_initial_sync_done(account_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
            }

            let lost_label_associations = provider.capabilities().mutate.labels
                && !cursor.is_empty()
                && !provider.is_backfill_cursor(&cursor)
                && !has_more
                && !self
                    .store
                    .account_has_message_labels(account_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
            let message_count = if lost_label_associations {
                self.store
                    .count_messages_by_account(account_id)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?
            } else {
                0
            };
            if message_count > 0 {
                tracing::warn!(
                    account = %account_id,
                    message_count,
                    "Account label associations empty — resetting sync cursor for full re-sync"
                );
                self.store
                    .set_sync_cursor(account_id, &SyncCursor::empty())
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?;
                progress(SyncProgress::Restarted);
                continue;
            }

            let touched_vec: Vec<ThreadId> = touched_threads.iter().cloned().collect();
            let live_threads = self
                .store
                .get_threads_batch(&touched_vec)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            let live_ids: HashSet<ThreadId> = live_threads.iter().map(|t| t.id.clone()).collect();
            let mut threads_changed = live_threads;
            for id in &touched_vec {
                if !live_ids.contains(id) {
                    threads_changed.push(Thread {
                        id: id.clone(),
                        account_id: account_id.clone(),
                        subject: String::new(),
                        participants: Vec::new(),
                        message_count: 0,
                        unread_count: 0,
                        latest_date: chrono::DateTime::<chrono::Utc>::UNIX_EPOCH,
                        snippet: String::new(),
                        message_ids: Vec::new(),
                    });
                }
            }

            return Ok(SyncOutcome {
                synced_count,
                upserted_message_ids,
                deleted,
                has_more,
                threads_changed,
            });
        }
    }

    async fn apply_system_label_flag_change(
        &self,
        message_id: &MessageId,
        change: &LabelChange,
    ) -> Result<(), MxrError> {
        for label in &change.added_labels {
            match label.as_str() {
                "UNREAD" => self
                    .store
                    .set_read(message_id, false, EventSource::Sync)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?,
                "STARRED" => self
                    .store
                    .set_starred(message_id, true, EventSource::Sync)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?,
                _ => {}
            }
        }

        for label in &change.removed_labels {
            match label.as_str() {
                "UNREAD" => self
                    .store
                    .set_read(message_id, true, EventSource::Sync)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?,
                "STARRED" => self
                    .store
                    .set_starred(message_id, false, EventSource::Sync)
                    .await
                    .map_err(|e| MxrError::Store(e.to_string()))?,
                _ => {}
            }
        }

        Ok(())
    }

    async fn rethread_account(
        &self,
        account_id: &AccountId,
    ) -> Result<HashSet<ThreadId>, MxrError> {
        tracing::debug!(account = %account_id, "rethreading account");
        let rows = self
            .store
            .list_threading_rows_by_account(account_id, 10_000)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;

        let (stored, threading_input): (Vec<(MessageId, ThreadId)>, Vec<ThreadingMessage>) = rows
            .into_iter()
            .map(|row| {
                let input = ThreadingMessage {
                    id: row.id.to_string(),
                    message_id: row.message_id_header,
                    in_reply_to: row.in_reply_to,
                    references: row.references,
                    date: row.date,
                    subject: row.subject,
                };
                ((row.id, row.thread_id), input)
            })
            .unzip();

        let by_threading_id: HashMap<&str, usize> = threading_input
            .iter()
            .enumerate()
            .map(|(index, message)| (message.id.as_str(), index))
            .collect();

        let mut touched: HashSet<ThreadId> = HashSet::new();

        for thread in thread_messages(&threading_input) {
            let member_indices: Vec<usize> = thread
                .messages
                .iter()
                .filter_map(|message_id| by_threading_id.get(message_id.as_str()).copied())
                .collect();

            let Some(first_member_index) = member_indices.first() else {
                continue;
            };

            let canonical_thread_index = by_threading_id
                .get(thread.root_message_id.as_str())
                .copied()
                .unwrap_or(*first_member_index);
            let canonical_thread_id = &stored[canonical_thread_index].1;

            for member_index in member_indices {
                let (message_id, thread_id) = &stored[member_index];
                if thread_id != canonical_thread_id {
                    touched.insert(thread_id.clone());
                    touched.insert(canonical_thread_id.clone());
                    self.store
                        .update_message_thread_id(message_id, canonical_thread_id)
                        .await
                        .map_err(|e| MxrError::Store(e.to_string()))?;
                }
            }
        }

        Ok(touched)
    }

    pub async fn get_body(&self, message_id: &MessageId) -> Result<MessageBody, MxrError> {
        self.store
            .get_body(message_id)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?
            .ok_or_else(|| MxrError::NotFound(format!("Body for message {message_id}")))
    }

    pub async fn check_snoozes(&self) -> Result<Vec<MessageId>, MxrError> {
        let now = chrono::Utc::now();
        let due = self
            .store
            .get_due_snoozes(now)
            .await
            .map_err(|e| MxrError::Store(e.to_string()))?;

        let mut woken = Vec::new();
        for snoozed in &due {
            self.store
                .remove_snooze(&snoozed.message_id)
                .await
                .map_err(|e| MxrError::Store(e.to_string()))?;
            woken.push(snoozed.message_id.clone());
        }

        Ok(woken)
    }
}

fn add_route_label(labels: &mut Vec<String>, route_label: Option<&str>) {
    if let Some(route_label) = route_label.filter(|label| !label.trim().is_empty()) {
        add_unique_label(labels, route_label);
    }
}

fn add_unique_label(labels: &mut Vec<String>, label: &str) {
    if !labels
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(label))
    {
        labels.push(label.to_string());
    }
}

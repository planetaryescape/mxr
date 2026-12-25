use super::{binding, job_key, load, HandlerError, ItemState};
use crate::handler::mutations::mutation_log_entry;
use crate::handler::provider_call::PROVIDER_MUTATION_TIMEOUT;
use crate::handler::{provider_push, search_reindex, LabelRefs};
use crate::state::AppState;
use mxr_core::{AccountId, Envelope, LabelId, MailSyncProvider, MessageId, MutationFailure};
use mxr_protocol::{ArchiveIdentityData, ArchiveItemData, MutationCommand};
use mxr_store::MessageChange;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::OwnedMutexGuard;

const MOST: usize = 50;
const INBOX: &str = "INBOX";
const STALE: &str = "Review is stale: message ownership, provider identity or Inbox membership changed; review again";
const ALREADY_OUTSIDE: &str = "Already outside Inbox at review; no provider effect needed";
const INTENT: &str = "Dispatch intent retained; provider completion is unproved. Query this operation; do not submit a new one";

type Outcome = Result<(), MutationFailure>;
type Settled = Vec<(MessageId, (ItemState, Option<String>))>;

/// Archives the messages of one account several at a time, for a provider
/// that has a grouped call and whose local labels change in place.
pub(super) struct Group<'a> {
    state: &'a AppState,
    identity: &'a ArchiveIdentityData,
    provider: Arc<dyn MailSyncProvider>,
    inbox: LabelId,
}

impl<'a> Group<'a> {
    pub(super) async fn open(
        state: &'a AppState,
        identity: &'a ArchiveIdentityData,
        account_id: &AccountId,
    ) -> Result<Option<Self>, HandlerError> {
        let provider = state
            .sync_provider_for_account(account_id)
            .filter(|provider| provider.mutates_labels_in_place())
            .filter(|provider| provider.label_group_limit() > 1);
        let Some(provider) = provider else {
            return Ok(None);
        };
        let labels = state.store.list_labels_by_account(account_id).await?;
        let inbox = LabelRefs::IdsOrNames
            .find(&labels, INBOX)
            .map(|label| label.id.clone());
        Ok(inbox.map(|inbox| Self {
            state,
            identity,
            provider,
            inbox,
        }))
    }

    pub(super) fn size(&self) -> usize {
        self.provider.label_group_limit().min(MOST)
    }

    pub(super) async fn archive(
        &self,
        mutation_id: &str,
        guard: &OwnedMutexGuard<()>,
        items: &[ArchiveItemData],
    ) -> Result<u32, HandlerError> {
        let held_back = self.send_waiting_changes(guard, items).await;
        let ids: Vec<MessageId> = items.iter().map(|item| item.message_id.clone()).collect();
        let envelopes: HashMap<MessageId, Envelope> = self
            .state
            .store
            .list_envelopes_by_ids(&ids)
            .await?
            .into_iter()
            .map(|envelope| (envelope.id.clone(), envelope))
            .collect();
        let sent = self.retain_intent(&ids, &envelopes, &held_back).await?;
        if sent.is_empty() {
            return Ok(0);
        }
        let outcomes = self.send(mutation_id, &sent).await;
        let settled: Settled = sent
            .iter()
            .map(|item| item.message_id.clone())
            .zip(outcomes.into_iter().map(describe))
            .collect();
        self.record(&settled, &envelopes).await
    }

    async fn send_waiting_changes(
        &self,
        guard: &OwnedMutexGuard<()>,
        items: &[ArchiveItemData],
    ) -> HashMap<MessageId, String> {
        let mut held_back = HashMap::new();
        for item in items {
            if !item.was_inbox {
                continue;
            }
            let sent =
                provider_push::settle(self.state, self.provider.as_ref(), guard, &item.message_id);
            if let Err(error) = sent.await {
                held_back.insert(
                    item.message_id.clone(),
                    format!("An earlier change has not reached the mail server yet, so Archive was not sent: {error}"),
                );
            }
        }
        held_back
    }

    async fn retain_intent(
        &self,
        ids: &[MessageId],
        envelopes: &HashMap<MessageId, Envelope>,
        held_back: &HashMap<MessageId, String>,
    ) -> Result<Vec<ArchiveItemData>, HandlerError> {
        loop {
            let (json, mut operation) = load(self.state, self.identity).await?;
            let mut sending = Vec::new();
            let mut finished = Vec::new();
            for item in &mut operation.items {
                if item.state != ItemState::Pending || !ids.contains(&item.message_id) {
                    continue;
                }
                let envelope = envelopes
                    .get(&item.message_id)
                    .filter(|envelope| binding(envelope, item));
                let (state, reason) = match (envelope, held_back.get(&item.message_id)) {
                    (None, _) => (ItemState::NotExecuted, STALE.to_string()),
                    (Some(envelope), _) if !item.was_inbox => {
                        finished.push(history(envelope));
                        (ItemState::Completed, ALREADY_OUTSIDE.to_string())
                    }
                    (Some(_), Some(reason)) => (ItemState::NotExecuted, reason.clone()),
                    (Some(envelope), None) => {
                        item.prior_flags_bits = envelope.flags.bits();
                        item.prior_label_provider_ids
                            .clone_from(&envelope.label_provider_ids);
                        sending.push(item.clone());
                        (ItemState::Unknown, INTENT.to_string())
                    }
                };
                item.state = state;
                item.reason = Some(reason);
            }
            let next = serde_json::to_string(&operation)?;
            if self.exchange(&json, &next, &finished).await? {
                return Ok(sending);
            }
        }
    }

    async fn send(&self, mutation_id: &str, items: &[ArchiveItemData]) -> Vec<Outcome> {
        let provider_ids: Vec<String> = items.iter().map(|item| item.provider_id.clone()).collect();
        let remove = [INBOX.to_string()];
        let call = self
            .provider
            .modify_labels_together(mutation_id, &provider_ids, &[], &remove);
        let mut outcomes = tokio::time::timeout(PROVIDER_MUTATION_TIMEOUT, call)
            .await
            .unwrap_or_default();
        outcomes.resize_with(items.len(), || {
            Err(MutationFailure::Unknown(mxr_core::MxrError::Provider(
                "the mail server gave no answer".into(),
            )))
        });
        outcomes
    }

    async fn record(
        &self,
        settled: &Settled,
        envelopes: &HashMap<MessageId, Envelope>,
    ) -> Result<u32, HandlerError> {
        let archived: Vec<MessageId> = settled
            .iter()
            .filter(|(_, (state, _))| *state == ItemState::Completed)
            .map(|(id, _)| id.clone())
            .collect();
        let changes: Vec<MessageChange> = archived
            .iter()
            .filter_map(|id| envelopes.get(id))
            .map(|envelope| MessageChange {
                remove: vec![self.inbox.clone()],
                ..history(envelope)
            })
            .collect();
        if let Err(error) = self.write_outcomes(settled, &changes).await {
            let receipts: Settled = settled
                .iter()
                .map(|(id, outcome)| (id.clone(), receipt(outcome, &error)))
                .collect();
            self.write_outcomes(&receipts, &[]).await?;
            return Ok(0);
        }
        if let Err(error) = search_reindex::reindex_messages_in_search(self.state, &archived).await
        {
            tracing::warn!(%error, "Archive completed but search refresh failed");
        }
        Ok(u32::try_from(archived.len()).unwrap_or(u32::MAX))
    }

    async fn write_outcomes(
        &self,
        settled: &Settled,
        changes: &[MessageChange],
    ) -> Result<(), HandlerError> {
        loop {
            let (json, mut operation) = load(self.state, self.identity).await?;
            for item in &mut operation.items {
                if let Some((_, (state, reason))) =
                    settled.iter().find(|(id, _)| *id == item.message_id)
                {
                    item.state = *state;
                    item.reason.clone_from(reason);
                }
            }
            let next = serde_json::to_string(&operation)?;
            if self.exchange(&json, &next, changes).await? {
                return Ok(());
            }
        }
    }

    async fn exchange(
        &self,
        expected: &str,
        next: &str,
        changes: &[MessageChange],
    ) -> Result<bool, HandlerError> {
        Ok(self
            .state
            .store
            .compare_exchange_archive_job_with_mail(
                &job_key(self.identity),
                expected,
                next,
                changes,
            )
            .await?)
    }
}

fn describe(outcome: Outcome) -> (ItemState, Option<String>) {
    match outcome {
        Ok(()) => (ItemState::Completed, None),
        Err(MutationFailure::NotAccepted(error)) => (
            ItemState::NotExecuted,
            Some(format!("Provider proved non-acceptance: {error}")),
        ),
        Err(MutationFailure::Unknown(error)) => (
            ItemState::Unknown,
            Some(format!(
                "Provider outcome unknown: {error}. Reconciliation required; never resubmit"
            )),
        ),
    }
}

fn receipt(
    (state, reason): &(ItemState, Option<String>),
    error: &HandlerError,
) -> (ItemState, Option<String>) {
    if *state != ItemState::Completed {
        return (*state, reason.clone());
    }
    (
        ItemState::ProviderSucceeded,
        Some(format!("Provider completed Archive; local reconciliation failed: {error}. Do not repeat the provider effect")),
    )
}

fn history(envelope: &Envelope) -> MessageChange {
    MessageChange {
        message_id: envelope.id.clone(),
        account_id: envelope.account_id.clone(),
        read: None,
        starred: None,
        add: Vec::new(),
        remove: Vec::new(),
        log: Some(mutation_log_entry(
            &MutationCommand::Archive {
                message_ids: vec![envelope.id.clone()],
            },
            envelope,
        )),
        push: None,
    }
}

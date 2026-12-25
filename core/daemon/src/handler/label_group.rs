use super::provider_call::PROVIDER_MUTATION_TIMEOUT;
use super::{provider_push, system_flag_effects, LabelRefs};
use crate::state::AppState;
use mxr_core::{
    AccountId, Envelope, Label, LabelId, MailSyncProvider, MessageId, MutationFailure, MxrError,
};
use mxr_store::{MailChange, MessageChange};
use std::collections::HashMap;
use tokio::sync::OwnedMutexGuard;

const MOST: usize = 50;

pub(super) type Outcome = Result<(), MutationFailure>;
pub(super) type HistoryEntry = (String, Option<String>);

/// How many messages one grouped call may carry, or `None` when this
/// provider changes one message at a time.
pub(super) fn size(provider: &dyn MailSyncProvider) -> Option<usize> {
    let limit = provider.label_group_limit();
    (provider.mutates_labels_in_place() && limit > 1).then(|| limit.min(MOST))
}

/// Sends one label change for many messages and answers one outcome for each,
/// in order. A message the provider did not answer for is `Unknown`.
pub(super) async fn send(
    provider: &dyn MailSyncProvider,
    mutation_id: &str,
    provider_ids: &[String],
    add: &[String],
    remove: &[String],
) -> Vec<Outcome> {
    let call = provider.modify_labels_together(mutation_id, provider_ids, add, remove);
    let mut outcomes = tokio::time::timeout(PROVIDER_MUTATION_TIMEOUT, call)
        .await
        .unwrap_or_default();
    outcomes.resize_with(provider_ids.len(), || {
        Err(MutationFailure::Unknown(MxrError::Provider(
            "the mail server gave no answer".into(),
        )))
    });
    outcomes
}

/// One change for a whole group: label references, and the read and starred
/// flags, which a provider with a grouped call keeps as labels.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct GroupEdit {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub read: Option<bool>,
    pub starred: Option<bool>,
}

impl GroupEdit {
    pub(super) fn labels(add: &[&str], remove: &[&str]) -> Self {
        let owned = |refs: &[&str]| refs.iter().map(|r| (*r).to_string()).collect();
        Self {
            add: owned(add),
            remove: owned(remove),
            ..Self::default()
        }
    }

    fn for_provider(&self) -> (Vec<String>, Vec<String>) {
        let (mut add, mut remove) = (self.add.clone(), self.remove.clone());
        let flags = [
            ("UNREAD", self.read.map(|read| !read)),
            ("STARRED", self.starred),
        ];
        for (label, wanted) in flags {
            let Some(wanted) = wanted else { continue };
            add.retain(|known| known != label);
            remove.retain(|known| known != label);
            let side = if wanted { &mut add } else { &mut remove };
            side.push(label.to_string());
        }
        (add, remove)
    }
}

#[derive(Debug)]
pub(super) enum NotReady {
    Missing,
    HeldBack(String),
}

#[derive(Debug)]
pub(super) enum GroupError {
    RateLimited {
        retry_after_secs: u64,
        message: String,
    },
    Refused(String),
    Unknown(String),
}

impl GroupError {
    pub(super) fn message(self) -> String {
        match self {
            Self::RateLimited { message, .. } | Self::Refused(message) | Self::Unknown(message) => {
                message
            }
        }
    }
}

impl From<MutationFailure> for GroupError {
    fn from(failure: MutationFailure) -> Self {
        match failure {
            MutationFailure::NotAccepted(
                error @ MxrError::RateLimited {
                    retry_after_secs, ..
                },
            ) => Self::RateLimited {
                retry_after_secs,
                message: error.to_string(),
            },
            MutationFailure::NotAccepted(error) => Self::Refused(error.to_string()),
            MutationFailure::Unknown(error) => Self::Unknown(format!(
                "the mail server gave no clear answer, so this may or may not have changed there: {error}"
            )),
        }
    }
}

/// Changes the messages of one account several at a time: one provider call
/// and one local commit for each group.
pub(super) struct LabelGroup<'a> {
    pub(super) state: &'a AppState,
    provider: &'a dyn MailSyncProvider,
    refs: LabelRefs,
    pub(super) labels: Vec<Label>,
    pub(super) size: usize,
}

impl<'a> LabelGroup<'a> {
    pub(super) async fn open(
        state: &'a AppState,
        provider: &'a dyn MailSyncProvider,
        account_id: &AccountId,
        refs: LabelRefs,
    ) -> Result<Option<Self>, sqlx::Error> {
        let Some(size) = size(provider) else {
            return Ok(None);
        };
        let labels = state.store.list_labels_by_account(account_id).await?;
        Ok(Some(Self {
            state,
            provider,
            refs,
            labels,
            size,
        }))
    }

    /// Reads the messages as they are now, after sending any earlier change
    /// that still waits for the provider. Answers one result for each id.
    pub(super) async fn ready(
        &self,
        guard: &OwnedMutexGuard<()>,
        ids: &[MessageId],
    ) -> Result<Vec<Result<Envelope, NotReady>>, sqlx::Error> {
        let mut held_back: HashMap<&MessageId, String> = HashMap::new();
        for id in ids {
            let waiting = if held_back.is_empty() {
                provider_push::settle(self.state, self.provider, guard, id)
                    .await
                    .err()
            } else {
                let queued = self.state.store.queued_push(id).await?;
                queued.map(|_| "it waits behind another one".to_string())
            };
            if let Some(reason) = waiting {
                held_back.insert(
                    id,
                    format!("an earlier change has not reached the mail server yet: {reason}"),
                );
            }
        }
        let stored: HashMap<MessageId, Envelope> = self
            .state
            .store
            .list_envelopes_by_ids(ids)
            .await?
            .into_iter()
            .map(|envelope| (envelope.id.clone(), envelope))
            .collect();
        Ok(ids
            .iter()
            .map(|id| match held_back.get(id) {
                Some(reason) => Err(NotReady::HeldBack(reason.clone())),
                None => stored.get(id).cloned().ok_or(NotReady::Missing),
            })
            .collect())
    }

    /// Makes one change to every message and answers one result for each, in
    /// order. Label counts are left for the caller to refresh.
    pub(super) async fn change(
        &self,
        _guard: &OwnedMutexGuard<()>,
        mutation_id: &str,
        edit: &GroupEdit,
        messages: &[(&Envelope, Option<HistoryEntry>)],
    ) -> Vec<Result<(), GroupError>> {
        let (add, remove) = edit.for_provider();
        let mut results: Vec<Result<(), GroupError>> = if add.is_empty() && remove.is_empty() {
            messages.iter().map(|_| Ok(())).collect()
        } else {
            let ids: Vec<String> = messages
                .iter()
                .map(|(envelope, _)| envelope.provider_id.clone())
                .collect();
            send(self.provider, mutation_id, &ids, &add, &remove)
                .await
                .into_iter()
                .map(|outcome| outcome.map_err(GroupError::from))
                .collect()
        };
        let changes: Vec<MessageChange> = results
            .iter()
            .zip(messages)
            .filter(|(result, _)| result.is_ok())
            .map(|(_, (envelope, log))| self.local_change(edit, envelope, log.clone()))
            .collect();
        if changes.is_empty() {
            return results;
        }
        let saved = self
            .state
            .store
            .apply_mail_change(&MailChange {
                messages: changes,
                counts_later: true,
                ..Default::default()
            })
            .await;
        if let Err(error) = saved {
            for result in results.iter_mut().filter(|result| result.is_ok()) {
                *result = Err(GroupError::Unknown(format!(
                    "the mail server took the change, but it could not be saved here: {error}"
                )));
            }
        }
        results
    }

    fn local_change(
        &self,
        edit: &GroupEdit,
        envelope: &Envelope,
        log: Option<HistoryEntry>,
    ) -> MessageChange {
        let ids = |refs: &[String]| -> Vec<LabelId> {
            refs.iter()
                .filter_map(|reference| self.refs.find(&self.labels, reference))
                .map(|label| label.id.clone())
                .collect()
        };
        let (read, starred) = system_flag_effects(&edit.add, &edit.remove);
        MessageChange {
            message_id: envelope.id.clone(),
            account_id: envelope.account_id.clone(),
            read: edit.read.or(read),
            starred: edit.starred.or(starred),
            add: ids(&edit.add),
            remove: ids(&edit.remove),
            log,
            push: None,
        }
    }
}

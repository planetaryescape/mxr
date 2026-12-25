use super::undo_restore::{repeats_a_flag, restore_snapshot, SnapshotError};
use super::HandlerError;
use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId};
use mxr_core::{Envelope, Label, MailSyncProvider, MessageFlags};
use mxr_store::{MailChange, MessageChange, ProviderPush, UndoEntry, UndoEntrySnapshot};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Restored {
    pub restored: Vec<MessageId>,
    pub moved_on_server: Vec<MessageId>,
    pub irreversible: u32,
    pub retryable: Vec<UndoEntrySnapshot>,
    pub last_error: Option<String>,
}

pub(super) async fn restore_mail(
    state: &AppState,
    entry: &UndoEntry,
) -> Result<Restored, HandlerError> {
    let ids: Vec<MessageId> = entry
        .snapshots
        .iter()
        .map(|snapshot| snapshot.message_id.clone())
        .collect();
    let stored: HashMap<MessageId, Envelope> = state
        .store
        .list_envelopes_by_ids(&ids)
        .await?
        .into_iter()
        .map(|envelope| (envelope.id.clone(), envelope))
        .collect();
    let mut by_account: HashMap<&AccountId, Vec<&UndoEntrySnapshot>> = HashMap::new();
    for snapshot in &entry.snapshots {
        by_account
            .entry(&snapshot.account_id)
            .or_default()
            .push(snapshot);
    }

    let mut outcome = Restored::default();
    let mut change = MailChange {
        mark_priors: entry
            .desk
            .as_ref()
            .map(|desk| desk.mode_done.clone())
            .unwrap_or_default(),
        ..Default::default()
    };
    let mut guards = Vec::new();
    for (account, snapshots) in by_account {
        let provider = match state.get_provider(Some(account)) {
            Ok(provider) => provider,
            Err(error) => {
                outcome.last_error = Some(format!("account unavailable: {error}"));
                outcome.retryable.extend(snapshots.into_iter().cloned());
                continue;
            }
        };
        if provider.mutates_labels_in_place() {
            let labels = state.store.list_labels_by_account(account).await?;
            for snapshot in snapshots {
                match stored.get(&snapshot.message_id) {
                    Some(envelope) => {
                        change.messages.push(put_back(snapshot, envelope, &labels));
                        outcome.restored.push(snapshot.message_id.clone());
                    }
                    None => {
                        outcome.irreversible += 1;
                        outcome.last_error = Some(format!(
                            "message `{}` no longer exists locally",
                            snapshot.message_id
                        ));
                    }
                }
            }
            continue;
        }
        let guard = state.acquire_provider_operation(account).await;
        for snapshot in snapshots {
            if let Some(earlier) = &snapshot.waiting {
                if stored.contains_key(&snapshot.message_id) {
                    change.earlier_pushes.push(earlier.clone());
                    outcome.restored.push(snapshot.message_id.clone());
                    continue;
                }
            }
            match state.store.queued_push(&snapshot.message_id).await? {
                Some(waiting) if waiting.tried => {
                    change.messages.push(undo_when_sent(snapshot));
                }
                Some(_) => {
                    change.cancelled_pushes.push(snapshot.message_id.clone());
                    change.messages.push(read_as_before(snapshot));
                }
                None => {
                    if !change.mark_priors.is_empty() {
                        let marks = MailChange {
                            mark_priors: std::mem::take(&mut change.mark_priors),
                            ..Default::default()
                        };
                        state.store.apply_mail_change(&marks).await?;
                    }
                    move_back(
                        state,
                        provider.as_ref(),
                        &guard,
                        entry,
                        snapshot,
                        &mut outcome,
                    )
                    .await;
                    continue;
                }
            }
            outcome.restored.push(snapshot.message_id.clone());
        }
        guards.push(guard);
    }
    state.store.apply_mail_change(&change).await?;
    drop(guards);
    state.notify_mail_changed_here();
    Ok(outcome)
}

async fn move_back(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    guard: &tokio::sync::OwnedMutexGuard<()>,
    entry: &UndoEntry,
    snapshot: &UndoEntrySnapshot,
    outcome: &mut Restored,
) {
    let attempt = restore_snapshot(state, provider, guard, entry.kind, snapshot).await;
    match attempt.outcome {
        Ok(()) => {
            outcome.restored.push(snapshot.message_id.clone());
            outcome.moved_on_server.push(snapshot.message_id.clone());
        }
        Err(SnapshotError::Irreversible(message)) => {
            outcome.irreversible += 1;
            outcome.last_error = Some(message);
        }
        Err(SnapshotError::Other(message)) => {
            outcome.retryable.push(snapshot.clone());
            outcome.last_error = Some(message);
        }
    }
}

fn was_read(snapshot: &UndoEntrySnapshot) -> bool {
    MessageFlags::from_bits_truncate(snapshot.prior_flags_bits).contains(MessageFlags::READ)
}

fn read_as_before(snapshot: &UndoEntrySnapshot) -> MessageChange {
    MessageChange {
        message_id: snapshot.message_id.clone(),
        account_id: snapshot.account_id.clone(),
        read: Some(was_read(snapshot)),
        starred: None,
        add: Vec::new(),
        remove: Vec::new(),
        log: None,
        push: None,
    }
}

fn undo_when_sent(snapshot: &UndoEntrySnapshot) -> MessageChange {
    MessageChange {
        push: Some(ProviderPush {
            message_id: snapshot.message_id.clone(),
            account_id: snapshot.account_id.clone(),
            read: Some(was_read(snapshot)),
            add: Vec::new(),
            remove: Vec::new(),
            back_to: Some(snapshot.prior_label_provider_ids.clone()),
        }),
        ..read_as_before(snapshot)
    }
}

fn put_back(snapshot: &UndoEntrySnapshot, envelope: &Envelope, labels: &[Label]) -> MessageChange {
    let had = |label: &Label| {
        snapshot
            .prior_label_provider_ids
            .contains(&label.provider_id)
    };
    let has = |label: &Label| envelope.label_provider_ids.contains(&label.provider_id);
    let inbox = super::LabelRefs::IdsOrNames
        .find(labels, "INBOX")
        .map(|label| &label.id);
    let archive = super::archive_held_before(labels, &snapshot.prior_label_provider_ids)
        .map(|label| &label.id);
    let real = || {
        labels
            .iter()
            .filter(|label| !repeats_a_flag(&label.provider_id))
    };
    let gained: Vec<&Label> = real().filter(|l| had(l) && !has(l)).collect();
    let lost: Vec<&Label> = real().filter(|l| has(l) && !had(l)).collect();
    let names = |labels: &[&Label]| -> Vec<String> {
        labels
            .iter()
            .map(|label| label.provider_id.clone())
            .collect()
    };
    let mut push_add = names(&gained);
    push_add.extend(
        labels
            .iter()
            .filter(|label| [inbox, archive].contains(&Some(&label.id)) && had(label) && has(label))
            .map(|label| label.provider_id.clone()),
    );
    MessageChange {
        add: gained.iter().map(|label| label.id.clone()).collect(),
        remove: lost.iter().map(|label| label.id.clone()).collect(),
        push: Some(ProviderPush {
            message_id: snapshot.message_id.clone(),
            account_id: snapshot.account_id.clone(),
            read: Some(was_read(snapshot)),
            add: push_add,
            remove: names(&lost),
            back_to: None,
        }),
        ..read_as_before(snapshot)
    }
}

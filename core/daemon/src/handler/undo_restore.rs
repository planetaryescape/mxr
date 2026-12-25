use super::label_group::{GroupEdit, GroupError, LabelGroup, NotReady};
use super::provider_call::is_gone;
use super::{reconcile_label_mutation, LabelRefs};
use crate::state::AppState;
use mxr_core::{AccountId, Envelope, MessageFlags, MessageId};
use mxr_store::{UndoEntrySnapshot, UndoableMutationKind};
use std::collections::HashMap;

pub(super) enum SnapshotError {
    Irreversible(String),
    Other(String),
}

pub(super) async fn restore_snapshot(
    state: &AppState,
    provider: &dyn mxr_core::MailSyncProvider,
    provider_guard: &tokio::sync::OwnedMutexGuard<()>,
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
) -> Result<(), SnapshotError> {
    super::provider_push::settle(state, provider, provider_guard, &snapshot.message_id)
        .await
        .map_err(SnapshotError::Other)?;
    let current = state
        .store
        .get_envelope(&snapshot.message_id)
        .await
        .map_err(|e| SnapshotError::Other(e.to_string()))?
        .ok_or_else(|| missing(snapshot))?;

    let undo_mutation_id = uuid::Uuid::now_v7().to_string();

    if kind == UndoableMutationKind::Star {
        restore_flag(
            state,
            provider,
            &undo_mutation_id,
            snapshot,
            &current.provider_id,
            current.flags,
            mxr_core::MessageFlags::STARRED,
        )
        .await?;
        return Ok(());
    }

    let (to_add, to_remove) = label_changes(kind, snapshot, &current);

    if !to_add.is_empty() || !to_remove.is_empty() {
        let target_provider_id = if provider.mutates_labels_in_place() || to_remove.is_empty() {
            current.provider_id.clone()
        } else {
            let matches_exact_folder = |pid: &str| -> bool {
                let Some((mailbox, _)) = pid.rsplit_once(':') else {
                    return false;
                };
                to_remove.iter().any(|label| {
                    if label.eq_ignore_ascii_case("INBOX") {
                        mailbox.eq_ignore_ascii_case("INBOX")
                    } else {
                        mailbox == label
                    }
                })
            };
            let matches_archive_alias = |pid: &str| -> bool {
                let Some((mailbox, _)) = pid.rsplit_once(':') else {
                    return false;
                };
                to_remove
                    .iter()
                    .any(|label| label.eq_ignore_ascii_case("ARCHIVE"))
                    && {
                        let leaf = mailbox
                            .rsplit(['/', '.'])
                            .next()
                            .unwrap_or(mailbox)
                            .trim()
                            .to_ascii_lowercase();
                        matches!(leaf.as_str(), "archive" | "archives")
                    }
            };
            if matches_exact_folder(&current.provider_id) {
                current.provider_id.clone()
            } else {
                let stored_pids = state
                    .store
                    .list_message_provider_ids(&snapshot.account_id, &snapshot.message_id)
                    .await
                    .map_err(|e| SnapshotError::Other(e.to_string()))?;
                stored_pids
                    .iter()
                    .find(|pid| matches_exact_folder(pid))
                    .or_else(|| {
                        if matches_archive_alias(&current.provider_id) {
                            Some(&current.provider_id)
                        } else {
                            stored_pids.iter().find(|pid| matches_archive_alias(pid))
                        }
                    })
                    .cloned()
                    .unwrap_or_else(|| current.provider_id.clone())
            }
        };
        provider
            .apply_mutation(
                &undo_mutation_id,
                &mxr_core::Mutation::ModifyLabels {
                    provider_message_id: target_provider_id.clone(),
                    add: to_add.clone(),
                    remove: to_remove.clone(),
                },
            )
            .await
            .map_err(classify_provider_error)?;
        let now = chrono::Utc::now().timestamp();
        if let Err(error) = state
            .store
            .record_mutation_applied(
                &undo_mutation_id,
                &target_provider_id,
                &snapshot.account_id,
                now,
            )
            .await
        {
            tracing::warn!(%error, "undo failed to record dedup row");
        }
        reconcile_label_mutation(state, provider, &snapshot.message_id, &to_add, &to_remove)
            .await
            .map_err(SnapshotError::Other)?;
    }

    if restores_read(kind) {
        let refreshed = state
            .store
            .get_envelope(&snapshot.message_id)
            .await
            .map_err(|e| SnapshotError::Other(e.to_string()))?;
        let (flag_provider_id, flag_current_flags) = match refreshed {
            Some(env) => (env.provider_id, env.flags),
            None => (current.provider_id.clone(), current.flags),
        };
        restore_flag(
            state,
            provider,
            &undo_mutation_id,
            snapshot,
            &flag_provider_id,
            flag_current_flags,
            mxr_core::MessageFlags::READ,
        )
        .await?;
    }

    Ok(())
}

async fn restore_flag(
    state: &AppState,
    provider: &dyn mxr_core::MailSyncProvider,
    undo_mutation_id: &str,
    snapshot: &UndoEntrySnapshot,
    current_provider_id: &str,
    current: MessageFlags,
    flag: MessageFlags,
) -> Result<(), SnapshotError> {
    let Some(prior) = flag_change(snapshot, current, flag) else {
        return Ok(());
    };
    let provider_message_id = current_provider_id.to_string();
    let starred = flag == MessageFlags::STARRED;
    let (mutation, dedup_suffix) = if starred {
        (
            mxr_core::Mutation::SetStarred {
                provider_message_id,
                starred: prior,
            },
            "starred",
        )
    } else {
        (
            mxr_core::Mutation::SetRead {
                provider_message_id,
                read: prior,
            },
            "read",
        )
    };
    provider
        .apply_mutation(undo_mutation_id, &mutation)
        .await
        .map_err(classify_provider_error)?;
    let now = chrono::Utc::now().timestamp();
    if let Err(error) = state
        .store
        .record_mutation_applied(
            undo_mutation_id,
            &format!("{current_provider_id}#{dedup_suffix}"),
            &snapshot.account_id,
            now,
        )
        .await
    {
        tracing::warn!(%error, "undo failed to record dedup row");
    }
    let stored = if starred {
        state
            .store
            .set_starred(&snapshot.message_id, prior, mxr_core::EventSource::User)
            .await
    } else {
        state
            .store
            .set_read(&snapshot.message_id, prior, mxr_core::EventSource::User)
            .await
    };
    stored.map_err(|e| SnapshotError::Other(e.to_string()))
}

/// Restores the messages of one account, in groups when the provider has a
/// grouped call. Answers one result for each snapshot, in order.
pub(super) async fn restore_account(
    state: &AppState,
    provider: &dyn mxr_core::MailSyncProvider,
    account_id: &AccountId,
    kind: UndoableMutationKind,
    snapshots: &[&UndoEntrySnapshot],
) -> Vec<Result<(), SnapshotError>> {
    let mut results = Vec::with_capacity(snapshots.len());
    if snapshots.len() > 1 {
        match LabelGroup::open(state, provider, account_id, LabelRefs::IdsOrNames).await {
            Ok(Some(group)) => return restore_in_groups(&group, account_id, kind, snapshots).await,
            Ok(None) => {}
            Err(error) => {
                let failed = |_: &&UndoEntrySnapshot| Err(SnapshotError::Other(error.to_string()));
                return snapshots.iter().map(failed).collect();
            }
        }
    }
    for snapshot in snapshots {
        let guard = state.acquire_provider_operation(account_id).await;
        results.push(restore_snapshot(state, provider, &guard, kind, snapshot).await);
    }
    results
}

async fn restore_in_groups(
    group: &LabelGroup<'_>,
    account_id: &AccountId,
    kind: UndoableMutationKind,
    snapshots: &[&UndoEntrySnapshot],
) -> Vec<Result<(), SnapshotError>> {
    let mut results = Vec::with_capacity(snapshots.len());
    let mut rate_limited: Option<String> = None;
    for chunk in snapshots.chunks(group.size) {
        if let Some(message) = &rate_limited {
            results.extend(
                chunk
                    .iter()
                    .map(|_| Err(SnapshotError::Other(message.clone()))),
            );
            continue;
        }
        match restore_group(group, account_id, kind, chunk).await {
            Ok(restored) => {
                results.extend(restored.results);
                rate_limited = restored.rate_limited;
            }
            Err(error) => results.extend(
                chunk
                    .iter()
                    .map(|_| Err(SnapshotError::Other(error.to_string()))),
            ),
        }
    }
    if let Err(error) = group.state.store.recalculate_label_counts(account_id).await {
        tracing::warn!(%error, %account_id, "undo could not refresh label counts");
    }
    results
}

struct GroupRestored {
    results: Vec<Result<(), SnapshotError>>,
    rate_limited: Option<String>,
}

async fn restore_group(
    group: &LabelGroup<'_>,
    account_id: &AccountId,
    kind: UndoableMutationKind,
    snapshots: &[&UndoEntrySnapshot],
) -> Result<GroupRestored, sqlx::Error> {
    let guard = group.state.acquire_provider_operation(account_id).await;
    let ids: Vec<MessageId> = snapshots
        .iter()
        .map(|snapshot| snapshot.message_id.clone())
        .collect();
    let ready = group.ready(&guard, &ids).await?;
    let mut results: Vec<Result<(), SnapshotError>> = Vec::with_capacity(snapshots.len());
    let mut by_edit: HashMap<GroupEdit, Vec<(usize, &Envelope)>> = HashMap::new();
    for (index, (snapshot, ready)) in snapshots.iter().zip(&ready).enumerate() {
        results.push(match ready {
            Ok(current) => {
                let edit = reverse_edit(kind, snapshot, current);
                by_edit.entry(edit).or_default().push((index, current));
                Ok(())
            }
            Err(NotReady::Missing) => Err(missing(snapshot)),
            Err(NotReady::HeldBack(reason)) => Err(SnapshotError::Other(reason.clone())),
        });
    }
    let mut rate_limited: Option<String> = None;
    for (edit, messages) in by_edit {
        if let Some(message) = &rate_limited {
            for (index, _) in messages {
                results[index] = Err(SnapshotError::Other(message.clone()));
            }
            continue;
        }
        let mutation_id = uuid::Uuid::now_v7().to_string();
        let targets: Vec<_> = messages
            .iter()
            .map(|(_, envelope)| (*envelope, None))
            .collect();
        let answers = group.change(&guard, &mutation_id, &edit, &targets).await;
        for ((index, _), answer) in messages.into_iter().zip(answers) {
            if let Err(GroupError::RateLimited { message, .. }) = &answer {
                rate_limited = Some(message.clone());
            }
            results[index] = answer.map_err(classify_group_error);
        }
    }
    Ok(GroupRestored {
        results,
        rate_limited,
    })
}

fn reverse_edit(
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
    current: &Envelope,
) -> GroupEdit {
    if kind == UndoableMutationKind::Star {
        return GroupEdit {
            starred: flag_change(snapshot, current.flags, MessageFlags::STARRED),
            ..GroupEdit::default()
        };
    }
    let (add, remove) = label_changes(kind, snapshot, current);
    GroupEdit {
        add,
        remove,
        read: restores_read(kind)
            .then(|| flag_change(snapshot, current.flags, MessageFlags::READ))
            .flatten(),
        starred: None,
    }
}

fn classify_group_error(error: GroupError) -> SnapshotError {
    match error {
        GroupError::Refused(message) if is_gone(&message) => SnapshotError::Irreversible(message),
        error => SnapshotError::Other(error.message()),
    }
}

fn missing(snapshot: &UndoEntrySnapshot) -> SnapshotError {
    SnapshotError::Irreversible(format!(
        "message `{}` no longer exists locally",
        snapshot.message_id
    ))
}

const fn restores_read(kind: UndoableMutationKind) -> bool {
    matches!(
        kind,
        UndoableMutationKind::SetRead
            | UndoableMutationKind::ReadAndArchive
            | UndoableMutationKind::DeskDone
            | UndoableMutationKind::ModeDone
    )
}

fn flag_change(
    snapshot: &UndoEntrySnapshot,
    current: MessageFlags,
    flag: MessageFlags,
) -> Option<bool> {
    let prior = MessageFlags::from_bits_truncate(snapshot.prior_flags_bits).contains(flag);
    (prior != current.contains(flag) || snapshot.uncertain).then_some(prior)
}

fn label_changes(
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
    current: &Envelope,
) -> (Vec<String>, Vec<String>) {
    let missing_from = |labels: &[String], others: &[String]| -> Vec<String> {
        let mut missing: Vec<String> = labels
            .iter()
            .filter(|label| !others.contains(label))
            .cloned()
            .collect();
        missing.sort_unstable();
        missing.dedup();
        missing
    };
    let prior = &snapshot.prior_label_provider_ids;
    let mut to_add = missing_from(prior, &current.label_provider_ids);
    let mut to_remove = missing_from(&current.label_provider_ids, prior);
    if snapshot.uncertain {
        let (may_remove, may_add) = uncertain_label_changes(kind, prior);
        for label in may_remove {
            if !to_add.contains(&label) {
                to_add.push(label);
            }
        }
        for label in may_add {
            if !to_remove.contains(&label) {
                to_remove.push(label);
            }
        }
    }
    (to_add, to_remove)
}

fn uncertain_label_changes(
    kind: UndoableMutationKind,
    prior: &[String],
) -> (Vec<String>, Vec<String>) {
    let had = |label: &str| prior.iter().any(|l| l == label);
    let inbox = || {
        if had("INBOX") {
            vec!["INBOX".to_string()]
        } else {
            Vec::new()
        }
    };
    let added = |label: &str| {
        if had(label) {
            Vec::new()
        } else {
            vec![label.to_string()]
        }
    };
    match kind {
        UndoableMutationKind::Archive
        | UndoableMutationKind::ReadAndArchive
        | UndoableMutationKind::DeskDone
        | UndoableMutationKind::ModeDone => (inbox(), Vec::new()),
        UndoableMutationKind::Trash => (inbox(), added("TRASH")),
        UndoableMutationKind::Spam => (inbox(), added("SPAM")),
        UndoableMutationKind::Labels => (prior.to_vec(), Vec::new()),
        UndoableMutationKind::SetRead
        | UndoableMutationKind::Star
        | UndoableMutationKind::Deferral
        | UndoableMutationKind::Highlight => (Vec::new(), Vec::new()),
    }
}

fn classify_provider_error(error: mxr_core::MxrError) -> SnapshotError {
    let message = error.to_string();
    if is_gone(&message) {
        SnapshotError::Irreversible(message)
    } else {
        SnapshotError::Other(message)
    }
}

use super::provider_call::is_gone;
use super::{reconcile_label_mutation, LabelRefs};
use crate::state::AppState;
use mxr_core::{Envelope, MessageFlags};
use mxr_store::{UndoEntrySnapshot, UndoableMutationKind};

pub(super) enum SnapshotError {
    Irreversible(String),
    Other(String),
}

pub(super) struct Attempt {
    pub outcome: Result<(), SnapshotError>,
    pub to_inbox: bool,
}

pub(super) async fn restore_snapshot(
    state: &AppState,
    provider: &dyn mxr_core::MailSyncProvider,
    provider_guard: &tokio::sync::OwnedMutexGuard<()>,
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
) -> Attempt {
    let mut to_inbox = snapshot.was_going_to_inbox;
    let outcome = restore(
        state,
        provider,
        provider_guard,
        kind,
        snapshot,
        &mut to_inbox,
    )
    .await;
    Attempt { outcome, to_inbox }
}

async fn restore(
    state: &AppState,
    provider: &dyn mxr_core::MailSyncProvider,
    provider_guard: &tokio::sync::OwnedMutexGuard<()>,
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
    to_inbox: &mut bool,
) -> Result<(), SnapshotError> {
    super::provider_push::settle(state, provider, provider_guard, &snapshot.message_id)
        .await
        .map_err(SnapshotError::Other)?;
    let current = state
        .store
        .get_envelope(&snapshot.message_id)
        .await
        .map_err(|e| SnapshotError::Other(e.to_string()))?
        .ok_or_else(|| {
            SnapshotError::Irreversible(format!(
                "message `{}` no longer exists locally",
                snapshot.message_id
            ))
        })?;

    let labels = state
        .store
        .list_labels_by_account(&snapshot.account_id)
        .await
        .map_err(|e| SnapshotError::Other(e.to_string()))?;
    let inbox = LabelRefs::IdsOrNames
        .find(&labels, "INBOX")
        .map_or("INBOX", |label| label.provider_id.as_str());
    *to_inbox |= goes_back_to_inbox(kind, snapshot, &current, inbox);
    let undo_mutation_id = uuid::Uuid::now_v7().to_string();

    let (to_add, to_remove) =
        label_changes(kind, snapshot, &current, provider.mutates_labels_in_place());

    if !to_add.is_empty() || !to_remove.is_empty() {
        let target_provider_id = if provider.mutates_labels_in_place() || to_remove.is_empty() {
            current.provider_id.clone()
        } else {
            super::folder_copy::copy_in(
                state,
                &snapshot.account_id,
                &snapshot.message_id,
                &current.provider_id,
                &to_remove,
            )
            .await
            .map_err(|e| SnapshotError::Other(e.to_string()))?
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

    let flags = flags_to_restore(kind, snapshot);
    if flags.is_empty() {
        return Ok(());
    }
    let refreshed = state
        .store
        .get_envelope(&snapshot.message_id)
        .await
        .map_err(|e| SnapshotError::Other(e.to_string()))?;
    let (flag_provider_id, flag_current_flags) = match refreshed {
        Some(env) => (env.provider_id, env.flags),
        None => (current.provider_id.clone(), current.flags),
    };
    for flag in [MessageFlags::READ, MessageFlags::STARRED] {
        if flags.contains(flag) {
            restore_flag(
                state,
                provider,
                &undo_mutation_id,
                snapshot,
                &flag_provider_id,
                flag_current_flags,
                flag,
            )
            .await?;
        }
    }

    Ok(())
}

fn goes_back_to_inbox(
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
    current: &Envelope,
    inbox: &str,
) -> bool {
    let named = |labels: &[String]| labels.iter().any(|label| label == inbox);
    moves_mail(kind)
        && named(&snapshot.prior_label_provider_ids)
        && !named(&current.label_provider_ids)
}

const fn moves_mail(kind: UndoableMutationKind) -> bool {
    !matches!(
        kind,
        UndoableMutationKind::Star | UndoableMutationKind::SetRead
    )
}

fn flags_to_restore(kind: UndoableMutationKind, snapshot: &UndoEntrySnapshot) -> MessageFlags {
    let named = MessageFlags::from_bits_truncate(snapshot.flags_named_as_labels);
    named
        | match kind {
            UndoableMutationKind::Star => MessageFlags::STARRED,
            UndoableMutationKind::SetRead
            | UndoableMutationKind::ReadAndArchive
            | UndoableMutationKind::DeskDone
            | UndoableMutationKind::ModeDone => MessageFlags::READ,
            UndoableMutationKind::Archive
            | UndoableMutationKind::Trash
            | UndoableMutationKind::Spam
            | UndoableMutationKind::Labels
            | UndoableMutationKind::Deferral
            | UndoableMutationKind::Highlight => MessageFlags::empty(),
        }
}

pub(super) fn repeats_a_flag(label: &str) -> bool {
    matches!(label, "UNREAD" | "STARRED")
}

fn label_changes(
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
    current: &Envelope,
    in_place: bool,
) -> (Vec<String>, Vec<String>) {
    if !moves_mail(kind) {
        return (Vec::new(), Vec::new());
    }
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
        to_add.extend(missing_from(&may_remove, &to_add));
        to_remove.extend(missing_from(&may_add, &to_remove));
    }
    if in_place {
        to_add.retain(|label| !repeats_a_flag(label));
        to_remove.retain(|label| !repeats_a_flag(label));
    }
    (to_add, to_remove)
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
    let prior = MessageFlags::from_bits_truncate(snapshot.prior_flags_bits).contains(flag);
    if prior == current.contains(flag) && !snapshot.uncertain {
        return Ok(());
    }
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

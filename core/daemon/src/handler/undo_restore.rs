use super::label_group::{GroupEdit, GroupError, LabelGroup, NotReady};
use super::mutations::log_non_fatal;
use super::provider_call::is_gone;
use super::{archive_held_before, inbox_provider_id, reconcile_label_mutation, LabelRefs};
use crate::state::AppState;
use mxr_core::{AccountId, Envelope, Label, MessageFlags, MessageId};
use mxr_store::{UndoEntrySnapshot, UndoableMutationKind};
use std::collections::HashMap;
use std::ops::RangeInclusive;

pub(super) enum SnapshotError {
    Irreversible(String),
    Other(String),
}

pub(super) struct Attempt {
    pub outcome: Result<(), SnapshotError>,
    pub to_inbox: bool,
}

impl Attempt {
    fn failed(snapshot: &UndoEntrySnapshot, message: &str) -> Self {
        Self {
            outcome: Err(SnapshotError::Other(message.to_string())),
            to_inbox: snapshot.was_going_to_inbox,
        }
    }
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
        .ok_or_else(|| missing(snapshot))?;

    let undo_mutation_id = uuid::Uuid::now_v7().to_string();

    let labels = state
        .store
        .list_labels_by_account(&snapshot.account_id)
        .await
        .map_err(|e| SnapshotError::Other(e.to_string()))?;
    let inbox = inbox_provider_id(&labels);
    *to_inbox |= goes_back_to_inbox(kind, snapshot, &current, &inbox);
    let in_place = provider.mutates_labels_in_place();
    let (mut to_add, to_remove) = label_changes(kind, snapshot, &current, &inbox, in_place);
    if in_place {
        name_archive_too(&mut to_add, snapshot, &labels, &inbox);
    }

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
    inbox: &str,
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
        let (may_remove, may_add) = uncertain_label_changes(kind, prior, inbox);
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

pub(super) async fn restore_account(
    state: &AppState,
    provider: &dyn mxr_core::MailSyncProvider,
    account_id: &AccountId,
    kind: UndoableMutationKind,
    snapshots: &[&UndoEntrySnapshot],
    done_given: Option<&RangeInclusive<i64>>,
) -> Vec<Attempt> {
    if snapshots.len() > 1 {
        match LabelGroup::open(state, provider, account_id, LabelRefs::IdsOrNames).await {
            Ok(Some(group)) => {
                return restore_in_groups(&group, account_id, kind, snapshots, done_given).await
            }
            Ok(None) => {}
            Err(error) => {
                let message = error.to_string();
                return snapshots
                    .iter()
                    .map(|snapshot| Attempt::failed(snapshot, &message))
                    .collect();
            }
        }
    }
    let mut attempts = Vec::with_capacity(snapshots.len());
    for snapshot in snapshots {
        let guard = state.acquire_provider_operation(account_id).await;
        let attempt = restore_snapshot(state, provider, &guard, kind, snapshot).await;
        lift_done(
            state,
            done_given,
            &[*snapshot],
            std::slice::from_ref(&attempt),
        )
        .await;
        attempts.push(attempt);
    }
    attempts
}

async fn lift_done(
    state: &AppState,
    done_given: Option<&RangeInclusive<i64>>,
    snapshots: &[&UndoEntrySnapshot],
    attempts: &[Attempt],
) {
    let Some(given) = done_given else {
        return;
    };
    let back: Vec<MessageId> = snapshots
        .iter()
        .zip(attempts)
        .filter(|(_, attempt)| attempt.to_inbox && attempt.outcome.is_ok())
        .map(|(snapshot, _)| snapshot.message_id.clone())
        .collect();
    log_non_fatal(
        "undo: mail that went back to the Inbox may still show as done",
        state
            .store
            .lift_done_marks(&back, *given.start(), *given.end())
            .await,
    );
}

async fn restore_in_groups(
    group: &LabelGroup<'_>,
    account_id: &AccountId,
    kind: UndoableMutationKind,
    snapshots: &[&UndoEntrySnapshot],
    done_given: Option<&RangeInclusive<i64>>,
) -> Vec<Attempt> {
    let mut attempts = Vec::with_capacity(snapshots.len());
    let mut rate_limited: Option<String> = None;
    for chunk in snapshots.chunks(group.size) {
        let failed = |message: &str| -> Vec<Attempt> {
            chunk
                .iter()
                .map(|snapshot| Attempt::failed(snapshot, message))
                .collect()
        };
        if let Some(message) = &rate_limited {
            attempts.extend(failed(message));
            continue;
        }
        match restore_group(group, account_id, kind, chunk, done_given).await {
            Ok(restored) => {
                attempts.extend(restored.attempts);
                rate_limited = restored.rate_limited;
            }
            Err(error) => attempts.extend(failed(&error.to_string())),
        }
    }
    if let Err(error) = group.state.store.recalculate_label_counts(account_id).await {
        tracing::warn!(%error, %account_id, "undo could not refresh label counts");
    }
    attempts
}

struct GroupRestored {
    attempts: Vec<Attempt>,
    rate_limited: Option<String>,
}

async fn restore_group(
    group: &LabelGroup<'_>,
    account_id: &AccountId,
    kind: UndoableMutationKind,
    snapshots: &[&UndoEntrySnapshot],
    done_given: Option<&RangeInclusive<i64>>,
) -> Result<GroupRestored, sqlx::Error> {
    let guard = group.state.acquire_provider_operation(account_id).await;
    let ids: Vec<MessageId> = snapshots
        .iter()
        .map(|snapshot| snapshot.message_id.clone())
        .collect();
    let ready = group.ready(&guard, &ids).await?;
    let inbox = inbox_provider_id(&group.labels);
    let mut attempts: Vec<Attempt> = Vec::with_capacity(snapshots.len());
    let mut by_edit: HashMap<GroupEdit, Vec<(usize, &Envelope)>> = HashMap::new();
    for (index, (snapshot, ready)) in snapshots.iter().zip(&ready).enumerate() {
        let mut to_inbox = snapshot.was_going_to_inbox;
        let outcome = match ready {
            Ok(current) => {
                to_inbox |= goes_back_to_inbox(kind, snapshot, current, &inbox);
                let edit = reverse_edit(kind, snapshot, current, &group.labels, &inbox);
                by_edit.entry(edit).or_default().push((index, current));
                Ok(())
            }
            Err(NotReady::Missing) => Err(missing(snapshot)),
            Err(NotReady::HeldBack(reason)) => Err(SnapshotError::Other(reason.clone())),
        };
        attempts.push(Attempt { outcome, to_inbox });
    }
    let mut rate_limited: Option<String> = None;
    for (edit, messages) in by_edit {
        if let Some(message) = &rate_limited {
            for (index, _) in messages {
                attempts[index].outcome = Err(SnapshotError::Other(message.clone()));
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
            attempts[index].outcome = answer.map_err(classify_group_error);
        }
    }
    lift_done(group.state, done_given, snapshots, &attempts).await;
    Ok(GroupRestored {
        attempts,
        rate_limited,
    })
}

fn reverse_edit(
    kind: UndoableMutationKind,
    snapshot: &UndoEntrySnapshot,
    current: &Envelope,
    labels: &[Label],
    inbox: &str,
) -> GroupEdit {
    let (mut add, remove) = label_changes(kind, snapshot, current, inbox, true);
    name_archive_too(&mut add, snapshot, labels, inbox);
    let flags = flags_to_restore(kind, snapshot);
    let restored = |flag| {
        flags
            .contains(flag)
            .then(|| flag_change(snapshot, current.flags, flag))
            .flatten()
    };
    GroupEdit {
        add,
        remove,
        read: restored(MessageFlags::READ),
        starred: restored(MessageFlags::STARRED),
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

fn flag_change(
    snapshot: &UndoEntrySnapshot,
    current: MessageFlags,
    flag: MessageFlags,
) -> Option<bool> {
    let prior = MessageFlags::from_bits_truncate(snapshot.prior_flags_bits).contains(flag);
    (prior != current.contains(flag) || snapshot.uncertain).then_some(prior)
}

fn name_archive_too(
    add: &mut Vec<String>,
    snapshot: &UndoEntrySnapshot,
    labels: &[Label],
    inbox: &str,
) {
    if !add.iter().any(|label| label == inbox) {
        return;
    }
    if let Some(archive) = archive_held_before(labels, &snapshot.prior_label_provider_ids) {
        if !add.contains(&archive.provider_id) {
            add.push(archive.provider_id.clone());
        }
    }
}

fn uncertain_label_changes(
    kind: UndoableMutationKind,
    prior: &[String],
    inbox: &str,
) -> (Vec<String>, Vec<String>) {
    let had = |label: &str| prior.iter().any(|l| l == label);
    let back_to_inbox = || {
        if had(inbox) {
            vec![inbox.to_string()]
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
        | UndoableMutationKind::ModeDone => (back_to_inbox(), Vec::new()),
        UndoableMutationKind::Trash => (back_to_inbox(), added("TRASH")),
        UndoableMutationKind::Spam => (back_to_inbox(), added("SPAM")),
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

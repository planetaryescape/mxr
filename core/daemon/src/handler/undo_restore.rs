use super::provider_call::is_gone;
use super::reconcile_label_mutation;
use crate::state::AppState;
use mxr_core::MessageFlags;
use mxr_store::{UndoEntrySnapshot, UndoableMutationKind};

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
        .ok_or_else(|| {
            SnapshotError::Irreversible(format!(
                "message `{}` no longer exists locally",
                snapshot.message_id
            ))
        })?;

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

    let prior_labels: std::collections::HashSet<&str> = snapshot
        .prior_label_provider_ids
        .iter()
        .map(String::as_str)
        .collect();
    let current_labels: std::collections::HashSet<&str> = current
        .label_provider_ids
        .iter()
        .map(String::as_str)
        .collect();

    let mut to_add: Vec<String> = prior_labels
        .difference(&current_labels)
        .map(|s| (*s).to_string())
        .collect();
    let mut to_remove: Vec<String> = current_labels
        .difference(&prior_labels)
        .map(|s| (*s).to_string())
        .collect();
    if snapshot.uncertain {
        let (may_remove, may_add) =
            uncertain_label_changes(kind, &snapshot.prior_label_provider_ids);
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

    if matches!(
        kind,
        UndoableMutationKind::SetRead
            | UndoableMutationKind::ReadAndArchive
            | UndoableMutationKind::DeskDone
            | UndoableMutationKind::ModeDone
    ) {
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

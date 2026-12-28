use super::{HandlerError, HandlerResult};
use crate::state::AppState;
use mxr_core::{AccountId, Envelope, Mutation, MutationFailure};
use mxr_protocol::{
    ArchiveIdentityData, ArchiveItemData, ArchiveItemStateData as ItemState, ArchiveOperationData,
    ArchiveWorkspaceData, MutationCommand, ResponseData,
};
use std::collections::{hash_map::Entry, HashMap};
use std::sync::Arc;

mod group;
mod runner;
#[cfg(test)]
pub(super) use runner::run as run_for_test;

const KIND: &str = "recoverable_archive";

fn failure(
    identity: &ArchiveIdentityData,
    code: &'static str,
    message: impl Into<String>,
) -> HandlerError {
    HandlerError::Archive {
        identity: Box::new(identity.clone()),
        kind: mxr_protocol::IpcErrorKind::InvalidRequest,
        code,
        message: message.into(),
        state: "refused",
    }
}

pub(super) fn with_identity_error(
    identity: &ArchiveIdentityData,
    error: HandlerError,
) -> HandlerError {
    match error {
        existing @ HandlerError::Archive { .. } => existing,
        other => HandlerError::Archive {
            identity: Box::new(identity.clone()),
            kind: mxr_protocol::IpcErrorKind::Store,
            code: "archive_persistence_error",
            message: other.to_string(),
            state: "receipt_unavailable",
        },
    }
}

fn job_key(identity: &ArchiveIdentityData) -> String {
    format!("{KIND}:{}:{}", identity.caller_id, identity.operation_id)
}

pub(super) async fn workspace(state: &AppState) -> HandlerResult {
    let (workspace_id, recovery_generation) = state.store.archive_workspace().await?;
    Ok(ResponseData::ArchiveWorkspace {
        workspace: ArchiveWorkspaceData {
            workspace_id,
            recovery_generation,
        },
    })
}

async fn validate_identity(
    state: &AppState,
    identity: &ArchiveIdentityData,
) -> Result<(), HandlerError> {
    for id in [
        &identity.operation_id,
        &identity.caller_id,
        &identity.workspace.workspace_id,
        &identity.workspace.recovery_generation,
    ] {
        if uuid::Uuid::parse_str(id).is_err() {
            return Err(failure(
                identity,
                "archive_invalid_identity",
                "Archive identity fields must be UUIDs",
            ));
        }
    }
    let current = state.store.read_archive_workspace().await?;
    if current
        .as_ref()
        .map(|(workspace, generation)| (workspace.as_str(), generation.as_str()))
        != Some((
            identity.workspace.workspace_id.as_str(),
            identity.workspace.recovery_generation.as_str(),
        ))
    {
        return Err(failure(identity, "archive_workspace_conflict", "Selected daemon workspace or recovery generation changed; use the original workspace to recover"));
    }
    Ok(())
}

fn canonical_ids(
    identity: &ArchiveIdentityData,
    mutation: &MutationCommand,
) -> Result<Vec<mxr_core::MessageId>, HandlerError> {
    let MutationCommand::Archive { message_ids } = mutation else {
        return Err(failure(
            identity,
            "archive_unsupported_command",
            "Durable recovery supports Archive only",
        ));
    };
    let mut ids = message_ids.clone();
    ids.sort_by_key(mxr_core::MessageId::as_str);
    ids.dedup();
    if ids.is_empty() {
        return Err(failure(
            identity,
            "archive_empty_selection",
            "Archive requires a nonempty reviewed selection",
        ));
    }
    Ok(ids)
}

async fn load(
    state: &AppState,
    identity: &ArchiveIdentityData,
) -> Result<(String, ArchiveOperationData), HandlerError> {
    let json = state
        .store
        .get_mutation_job(&job_key(identity))
        .await?
        .ok_or_else(|| {
            failure(
                identity,
                "archive_not_found",
                "No retained Archive review or acceptance for this identity",
            )
        })?;
    let operation: ArchiveOperationData = serde_json::from_str(&json)?;
    if operation.identity != *identity {
        return Err(failure(
            identity,
            "archive_identity_conflict",
            "Archive identity differs from the retained review",
        ));
    }
    Ok((json, operation))
}

fn check_selection(
    identity: &ArchiveIdentityData,
    operation: &ArchiveOperationData,
    ids: &[mxr_core::MessageId],
) -> Result<(), HandlerError> {
    if operation
        .items
        .iter()
        .map(|item| &item.message_id)
        .ne(ids.iter())
    {
        return Err(failure(
            identity,
            "archive_payload_conflict",
            "Archive selection differs from the immutable review",
        ));
    }
    Ok(())
}

fn binding(envelope: &Envelope, item: &ArchiveItemData, inbox: &str) -> bool {
    envelope.account_id == item.account_id
        && envelope.provider_id == item.provider_id
        && in_inbox(envelope, inbox) == item.was_inbox
}

const ALREADY_MOVED: &str = "An earlier change already took it out of Inbox";

fn in_inbox(envelope: &Envelope, inbox: &str) -> bool {
    names_inbox(&envelope.label_provider_ids, inbox)
}

fn names_inbox(labels: &[String], inbox: &str) -> bool {
    labels.iter().any(|label| label == inbox)
}

async fn inbox_id(state: &AppState, account_id: &AccountId) -> Result<String, sqlx::Error> {
    let labels = state.store.list_labels_by_account(account_id).await?;
    Ok(super::inbox_provider_id(&labels))
}

pub(super) async fn preview(
    state: &AppState,
    identity: &ArchiveIdentityData,
    mutation: &MutationCommand,
) -> HandlerResult {
    validate_identity(state, identity).await?;
    let ids = canonical_ids(identity, mutation)?;
    let key = job_key(identity);
    if state.store.get_mutation_job(&key).await?.is_some() {
        let (_, operation) = load(state, identity).await?;
        check_selection(identity, &operation, &ids)?;
        return Ok(ResponseData::ArchiveOperation { operation });
    }
    let mut items = Vec::with_capacity(ids.len());
    let mut inboxes: HashMap<AccountId, String> = HashMap::new();
    for message_id in ids.iter() {
        let envelope = state.store.get_envelope(message_id).await?.ok_or_else(|| {
            failure(
                identity,
                "archive_message_missing",
                format!("Message {message_id} no longer exists; review a new selection"),
            )
        })?;
        let inbox = match inboxes.entry(envelope.account_id.clone()) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => new.insert(inbox_id(state, &envelope.account_id).await?),
        };
        let was_inbox = in_inbox(&envelope, inbox);
        items.push(ArchiveItemData {
            message_id: message_id.clone(),
            account_id: envelope.account_id,
            provider_id: envelope.provider_id,
            prior_flags_bits: envelope.flags.bits(),
            prior_label_provider_ids: envelope.label_provider_ids.clone(),
            was_inbox,
            state: ItemState::Pending,
            reason: None,
        });
    }
    let operation = ArchiveOperationData {
        identity: identity.clone(),
        review_id: uuid::Uuid::now_v7().to_string(),
        mutation_id: uuid::Uuid::now_v7().to_string(),
        accepted: false,
        undo_available: false,
        running: false,
        stop_requested: false,
        started_at: chrono::Utc::now().timestamp_millis(),
        items,
    };
    state
        .store
        .insert_archive_job(
            &key,
            operation.started_at,
            &serde_json::to_string(&operation)?,
        )
        .await?;
    let (_, operation) = load(state, identity).await?;
    check_selection(identity, &operation, &ids)?;
    Ok(ResponseData::ArchiveOperation { operation })
}

pub(super) async fn get(state: &AppState, identity: &ArchiveIdentityData) -> HandlerResult {
    validate_identity(state, identity).await?;
    let running = state
        .archive_runners
        .lock()
        .contains_key(&job_key(identity));
    let (_, mut operation) = load(state, identity).await?;
    operation.running = running;
    operation.undo_available = state
        .store
        .read_undo_entry(&operation.mutation_id)
        .await?
        .is_some_and(|entry| entry.expires_at >= chrono::Utc::now().timestamp());
    Ok(ResponseData::ArchiveOperation { operation })
}

struct RunnerGuard {
    state: Arc<AppState>,
    key: String,
    done: Arc<tokio::sync::Notify>,
}

impl Drop for RunnerGuard {
    fn drop(&mut self) {
        self.state.archive_runners.lock().remove(&self.key);
        self.done.notify_waiters();
    }
}

pub(super) const STOPPED_REASON: &str = "Stopped because you undid this archive";

pub(super) enum StopForUndo {
    NotArchive,
    Stopped { has_undo_items: bool },
}

pub(super) async fn stop_for_undo(
    state: &AppState,
    mutation_id: &str,
) -> Result<StopForUndo, HandlerError> {
    let Some((key, _)) = state
        .store
        .find_archive_job_by_mutation_id(mutation_id)
        .await?
    else {
        return Ok(StopForUndo::NotArchive);
    };
    let was_running = state.archive_runners.lock().contains_key(&key);
    let (identity, had_pending, was_already_stopped) = loop {
        let Some(json) = state.store.get_mutation_job(&key).await? else {
            return Ok(StopForUndo::NotArchive);
        };
        let mut operation: ArchiveOperationData = serde_json::from_str(&json)?;
        let identity = operation.identity.clone();
        let was_already_stopped = operation.stop_requested;
        let mut had_pending = false;
        operation.stop_requested = true;
        for item in &mut operation.items {
            if item.state == ItemState::Pending {
                item.state = ItemState::NotExecuted;
                item.reason = Some(STOPPED_REASON.into());
                had_pending = true;
            }
        }
        if was_already_stopped && !had_pending {
            break (identity, false, true);
        }
        let next = serde_json::to_string(&operation)?;
        if state
            .store
            .compare_exchange_archive_job(&key, &json, &next)
            .await?
        {
            break (identity, had_pending, was_already_stopped);
        }
    };

    if was_already_stopped && !had_pending && !was_running {
        return Ok(StopForUndo::NotArchive);
    }

    loop {
        let active = state.archive_runners.lock().get(&key).cloned();
        let Some(done) = active else {
            break;
        };
        let notified = done.notified();
        if !state.archive_runners.lock().contains_key(&key) {
            break;
        }
        notified.await;
    }

    if !was_running && !had_pending {
        return Ok(StopForUndo::NotArchive);
    }

    let mut inboxes = HashMap::new();
    let has_undo_items = runner::sync_undo_entry(state, &identity, &mut inboxes).await?;
    Ok(StopForUndo::Stopped { has_undo_items })
}

pub(super) async fn submit(
    state: Arc<AppState>,
    source: mxr_protocol::ClientKind,
    identity: &ArchiveIdentityData,
    review_id: &str,
    mutation: &MutationCommand,
) -> HandlerResult {
    validate_identity(&state, identity).await?;
    let ids = canonical_ids(identity, mutation)?;
    let operation = loop {
        let (json, mut operation) = load(&state, identity).await?;
        check_selection(identity, &operation, &ids)?;
        if operation.review_id != review_id {
            return Err(failure(
                identity,
                "archive_review_conflict",
                "Archive review token differs from the retained review",
            ));
        }
        if operation.accepted {
            break operation;
        }
        operation.accepted = true;
        if state
            .store
            .compare_exchange_archive_job(
                &job_key(identity),
                &json,
                &serde_json::to_string(&operation)?,
            )
            .await?
        {
            state.activity.record(crate::activity::OwnedEntry {
                ts: crate::activity::current_unix_ms(),
                account_id: None,
                source,
                action: "mail.archive".into(),
                target_kind: Some("message".into()),
                target_id: operation.items.first().map(|item| item.message_id.as_str().clone()),
                tier: crate::activity::tier::tier_for("mail.archive"),
                context: Some(serde_json::json!({
                    "count": operation.items.len(),
                    "target_ids": operation.items.iter().map(|item| item.message_id.as_str()).collect::<Vec<_>>(),
                    "operation_id": identity.operation_id,
                    "mutation_id": operation.mutation_id,
                    "phase": "accepted",
                })),
            });
            break operation;
        }
    };
    if operation.stop_requested
        || !operation
            .items
            .iter()
            .any(|item| item.state == ItemState::Pending)
    {
        return get(&state, identity).await;
    }
    let mut operation = operation;
    let key = job_key(identity);
    let done = Arc::new(tokio::sync::Notify::new());
    {
        let mut runners = state.archive_runners.lock();
        if runners.contains_key(&key) {
            operation.running = true;
            return Ok(ResponseData::ArchiveOperation { operation });
        }
        runners.insert(key.clone(), Arc::clone(&done));
    }
    operation.running = true;
    let identity = identity.clone();
    tokio::spawn(async move {
        let _guard = RunnerGuard {
            state: Arc::clone(&state),
            key,
            done,
        };
        match runner::run(&state, &identity).await {
            Ok(completed) => {
                crate::chimes::play_for_archive_completion(&state, source, completed);
            }
            Err(error) => {
                tracing::warn!(operation_id = %identity.operation_id, %error, "Archive receipt processing stopped; query retained state before retry");
            }
        }
    });
    Ok(ResponseData::ArchiveOperation { operation })
}

fn refused(error: &mxr_core::MxrError) -> String {
    let error = error.to_string();
    let reason = error.strip_prefix("Provider error: ").unwrap_or(&error);
    format!("The mail server refused it: {reason}")
}

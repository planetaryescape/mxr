use super::*;
use crate::handler::search_reindex;
use mxr_core::{AccountId, MessageId};
use tokio::sync::OwnedMutexGuard;

async fn transition(
    state: &AppState,
    identity: &ArchiveIdentityData,
    id: &mxr_core::MessageId,
    expected: ItemState,
    next: ItemState,
    reason: Option<String>,
) -> Result<bool, HandlerError> {
    transition_with_history(state, identity, id, expected, next, reason, None).await
}

async fn transition_with_history(
    state: &AppState,
    identity: &ArchiveIdentityData,
    id: &mxr_core::MessageId,
    expected: ItemState,
    next: ItemState,
    reason: Option<String>,
    completed_envelope: Option<&Envelope>,
) -> Result<bool, HandlerError> {
    loop {
        let (json, mut operation) = load(state, identity).await?;
        let Some(item) = operation
            .items
            .iter_mut()
            .find(|item| item.message_id == *id)
        else {
            return Ok(false);
        };
        if item.state != expected {
            return Ok(false);
        }
        item.state = next;
        item.reason.clone_from(&reason);
        if let Some(envelope) = completed_envelope {
            item.prior_flags_bits = envelope.flags.bits();
            item.prior_label_provider_ids
                .clone_from(&envelope.label_provider_ids);
        }
        let next_json = serde_json::to_string(&operation)?;
        let won = if let Some(envelope) = completed_envelope {
            let (summary, details) = super::super::mutations::mutation_log_entry(
                &MutationCommand::Archive {
                    message_ids: vec![id.clone()],
                },
                envelope,
            );
            let message_id = envelope.id.as_str();
            state
                .store
                .compare_exchange_archive_job_with_event(
                    &job_key(identity),
                    &json,
                    &next_json,
                    &summary,
                    mxr_store::EventLogRefs {
                        account_id: Some(&envelope.account_id),
                        message_id: Some(&message_id),
                        rule_id: None,
                    },
                    details.as_deref(),
                )
                .await?
        } else {
            state
                .store
                .compare_exchange_archive_job(&job_key(identity), &json, &next_json)
                .await?
        };
        if won {
            return Ok(true);
        }
    }
}

async fn dispatch_intent(
    state: &AppState,
    identity: &ArchiveIdentityData,
    item: &ArchiveItemData,
    current: &Envelope,
) -> Result<bool, HandlerError> {
    loop {
        let (json, mut operation) = load(state, identity).await?;
        if operation.stop_requested {
            let mut changed = false;
            for entry in &mut operation.items {
                if entry.state == ItemState::Pending {
                    entry.state = ItemState::NotExecuted;
                    entry.reason = Some(STOPPED_REASON.into());
                    changed = true;
                }
            }
            if !changed
                || state
                    .store
                    .compare_exchange_archive_job(
                        &job_key(identity),
                        &json,
                        &serde_json::to_string(&operation)?,
                    )
                    .await?
            {
                return Ok(false);
            }
            continue;
        }
        let Some(retained) = operation
            .items
            .iter_mut()
            .find(|entry| entry.message_id == item.message_id)
        else {
            return Ok(false);
        };
        if retained.state != ItemState::Pending {
            return Ok(false);
        }
        retained.state = ItemState::Unknown;
        retained.reason = Some("Sent to the mail server and not confirmed yet. Do not archive it again until the result is known".into());
        retained.prior_flags_bits = current.flags.bits();
        retained
            .prior_label_provider_ids
            .clone_from(&current.label_provider_ids);
        if state
            .store
            .compare_exchange_archive_job(
                &job_key(identity),
                &json,
                &serde_json::to_string(&operation)?,
            )
            .await?
        {
            return Ok(true);
        }
    }
}

async fn archive_one(
    state: &AppState,
    identity: &ArchiveIdentityData,
    mutation_id: &str,
    guard: &OwnedMutexGuard<()>,
    item: &ArchiveItemData,
) -> Result<bool, HandlerError> {
    let mut completed = false;
    let current = state.store.get_envelope(&item.message_id).await?;
    let inbox = inbox_id(state, &item.account_id).await?;
    if !current
        .as_ref()
        .is_some_and(|env| binding(env, item, &inbox))
    {
        transition(
            state,
            identity,
            &item.message_id,
            ItemState::Pending,
            ItemState::NotExecuted,
            Some("This message changed after you chose it. Choose it again".into()),
        )
        .await?;
        return Ok(false);
    }
    let Some(provider) = state.sync_provider_for_account(&item.account_id) else {
        transition(
            state,
            identity,
            &item.message_id,
            ItemState::Pending,
            ItemState::NotExecuted,
            Some(
                "No provider configured for the reviewed account; no effect was dispatched".into(),
            ),
        )
        .await?;
        return Ok(false);
    };
    let Some(current) = current else {
        return Ok(false);
    };
    if !item.was_inbox {
        transition_with_history(
            state,
            identity,
            &item.message_id,
            ItemState::Pending,
            ItemState::Completed,
            Some("Already out of the Inbox".into()),
            Some(&current),
        )
        .await?;
        return Ok(false);
    }
    let settled = match crate::handler::provider_push::settle(
        state,
        provider.as_ref(),
        guard,
        &item.message_id,
    )
    .await
    {
        Ok(settled) => settled,
        Err(error) => {
            transition(
                state,
                identity,
                &item.message_id,
                ItemState::Pending,
                ItemState::NotExecuted,
                Some(format!(
                    "An earlier change has not reached the mail server yet, so Archive was not sent: {error}"
                )),
            )
            .await?;
            return Ok(false);
        }
    };
    let now = if settled {
        state.store.get_envelope(&item.message_id).await?
    } else {
        None
    };
    let current = now.unwrap_or(current);
    if settled && !in_inbox(&current, &inbox) {
        return transition_with_history(
            state,
            identity,
            &item.message_id,
            ItemState::Pending,
            ItemState::Completed,
            Some(ALREADY_MOVED.into()),
            Some(&current),
        )
        .await;
    }
    if !dispatch_intent(state, identity, item, &current).await? {
        return Ok(false);
    }
    let mutation = Mutation::ModifyLabels {
        provider_message_id: current.provider_id.clone(),
        add: vec![],
        remove: vec!["INBOX".into()],
    };
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        provider.apply_mutation_classified(mutation_id, &mutation),
    )
    .await;
    match result {
        Ok(Ok(())) => {
            transition(
                state,
                identity,
                &item.message_id,
                ItemState::Unknown,
                ItemState::ProviderSucceeded,
                Some("Archived on the mail server. mxr is updating its own copy".into()),
            )
            .await?;
            match crate::handler::reconcile_label_mutation(
                state,
                provider.as_ref(),
                &item.message_id,
                &[],
                &["INBOX".into()],
            )
            .await
            {
                Ok(()) => {
                    if transition_with_history(
                        state,
                        identity,
                        &item.message_id,
                        ItemState::ProviderSucceeded,
                        ItemState::Completed,
                        None,
                        Some(&current),
                    )
                    .await?
                    {
                        completed = true;
                    }
                    mark_for_search(state, &item.message_id).await;
                }
                Err(error) => {
                    transition(state, identity, &item.message_id, ItemState::ProviderSucceeded, ItemState::ProviderSucceeded, Some(format!("Archived on the mail server, but mxr could not update its own copy: {error}. Do not archive it again"))).await?;
                }
            }
        }
        Ok(Err(MutationFailure::NotAccepted(error))) => {
            transition(
                state,
                identity,
                &item.message_id,
                ItemState::Unknown,
                ItemState::NotExecuted,
                Some(refused(&error)),
            )
            .await?;
        }
        Ok(Err(MutationFailure::Unknown(error))) => {
            transition(
                state,
                identity,
                &item.message_id,
                ItemState::Unknown,
                ItemState::Unknown,
                Some(format!(
                    "mxr could not confirm this with the mail server ({error}). Do not archive it again until the result is known"
                )),
            )
            .await?;
        }
        Err(_) => {
            transition(
                state,
                identity,
                &item.message_id,
                ItemState::Unknown,
                ItemState::Unknown,
                Some(
                    "The mail server did not answer in time. Do not archive it again until the result is known"
                        .into(),
                ),
            )
            .await?;
        }
    }
    Ok(completed)
}

async fn mark_for_search(state: &AppState, message_id: &MessageId) {
    let ids = std::slice::from_ref(message_id);
    let Err(error) = state.store.mark_search_reindex_pending(ids).await else {
        return;
    };
    tracing::warn!(%error, "failed to mark an archived message for search; refreshing it now");
    if let Err(error) = search_reindex::reindex_messages_in_search(state, ids).await {
        tracing::warn!(%error, "Archive completed but search refresh failed");
    }
}

fn pending_by_account(items: Vec<ArchiveItemData>) -> Vec<(AccountId, Vec<ArchiveItemData>)> {
    let mut accounts: Vec<(AccountId, Vec<ArchiveItemData>)> = Vec::new();
    for item in items {
        if item.state != ItemState::Pending {
            continue;
        }
        match accounts.iter_mut().find(|(id, _)| *id == item.account_id) {
            Some((_, pending)) => pending.push(item),
            None => accounts.push((item.account_id.clone(), vec![item])),
        }
    }
    accounts
}

async fn archive_all(
    state: &AppState,
    identity: &ArchiveIdentityData,
    mutation_id: &str,
    items: Vec<ArchiveItemData>,
    inboxes: &mut HashMap<AccountId, String>,
) -> Result<u32, HandlerError> {
    let mut completed = 0;
    for (account_id, items) in pending_by_account(items) {
        let mut rest = items.as_slice();
        while !rest.is_empty() {
            let (_, current_operation) = load(state, identity).await?;
            if current_operation.stop_requested {
                return Ok(completed);
            }
            let guard = state.acquire_provider_operation(&account_id).await;
            validate_identity(state, identity).await?;
            let (_, current_operation) = load(state, identity).await?;
            if current_operation.stop_requested {
                return Ok(completed);
            }
            let group = group::Group::open(state, identity, &account_id).await?;
            let size = group.as_ref().map_or(1, group::Group::size);
            let (now, later) = rest.split_at(size.min(rest.len()));
            match group {
                Some(group) => {
                    completed += group.archive(mutation_id, &guard, now).await?;
                }
                None => {
                    for item in now {
                        let (_, current_operation) = load(state, identity).await?;
                        if current_operation.stop_requested {
                            return Ok(completed);
                        }
                        completed += u32::from(
                            archive_one(state, identity, mutation_id, &guard, item).await?,
                        );
                    }
                }
            }
            drop(guard);
            if let Err(error) = sync_undo_entry(state, identity, inboxes).await {
                tracing::warn!(%error, "Archive batch succeeded but incremental undo update failed");
            }
            rest = later;
        }
    }
    Ok(completed)
}

pub(super) async fn sync_undo_entry(
    state: &AppState,
    identity: &ArchiveIdentityData,
    inboxes: &mut HashMap<AccountId, String>,
) -> Result<bool, HandlerError> {
    let (_, operation) = load(state, identity).await?;
    for item in &operation.items {
        if !inboxes.contains_key(&item.account_id) {
            let inbox = inbox_id(state, &item.account_id).await?;
            inboxes.insert(item.account_id.clone(), inbox);
        }
    }
    let snapshots = operation
        .items
        .iter()
        .filter(|item| {
            item.was_inbox
                && names_inbox(&item.prior_label_provider_ids, &inboxes[&item.account_id])
                && matches!(
                    item.state,
                    ItemState::Completed | ItemState::ProviderSucceeded | ItemState::Unknown
                )
        })
        .map(|item| mxr_store::UndoEntrySnapshot {
            message_id: item.message_id.clone(),
            account_id: item.account_id.clone(),
            provider_id: item.provider_id.clone(),
            prior_flags_bits: item.prior_flags_bits,
            prior_label_provider_ids: item.prior_label_provider_ids.clone(),
            uncertain: item.state != ItemState::Completed,
            flags_named_as_labels: 0,
            was_going_to_inbox: false,
            waiting: None,
        })
        .collect::<Vec<_>>();
    if snapshots.is_empty() {
        return Ok(false);
    }
    let now = chrono::Utc::now().timestamp();
    let entry = mxr_store::UndoEntry {
        mutation_id: operation.mutation_id,
        kind: mxr_store::UndoableMutationKind::Archive,
        snapshots,
        desk: None,
        applied_at: now,
        expires_at: now + crate::handler::mutations::UNDO_WINDOW_SECS,
    };
    if let Err(error) = state.store.write_undo_entry(&entry).await {
        tracing::warn!(%error, "Archive provider outcomes retained but undo unavailable");
    }
    Ok(true)
}

pub(in crate::handler) async fn run(
    state: &AppState,
    identity: &ArchiveIdentityData,
) -> Result<u32, HandlerError> {
    state
        .ensure_effects_allowed()
        .map_err(HandlerError::Message)?;
    let (_, operation) = load(state, identity).await?;
    if operation.stop_requested
        || !operation
            .items
            .iter()
            .any(|item| item.state == ItemState::Pending)
    {
        return Ok(0);
    }
    let mut inboxes: HashMap<AccountId, String> = HashMap::new();
    let archived = archive_all(
        state,
        identity,
        &operation.mutation_id,
        operation.items,
        &mut inboxes,
    )
    .await;
    search_reindex::drain_search_reindex_pending(state).await;
    let completed = archived?;
    let _ = sync_undo_entry(state, identity, &mut inboxes).await?;
    Ok(completed)
}

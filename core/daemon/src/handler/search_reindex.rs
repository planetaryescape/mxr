use crate::state::AppState;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

const PENDING_REINDEX_BATCH: u32 = 500;
const RETRY: Duration = Duration::from_secs(30);

pub(super) async fn reindex_messages_in_search(
    state: &AppState,
    message_ids: &[mxr_core::MessageId],
) -> Result<(), String> {
    let mut unrecorded = state.search_reindex.lock().await;
    let pending = state
        .store
        .list_search_reindex_pending(PENDING_REINDEX_BATCH)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "failed to list messages waiting for a search reindex");
            Vec::new()
        });

    let mut seen = HashSet::new();
    let targets: Vec<mxr_core::MessageId> = message_ids
        .iter()
        .chain(pending.iter().map(|mark| &mark.message_id))
        .chain(unrecorded.iter())
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect();
    if targets.is_empty() {
        return Ok(());
    }

    let mut batch = mxr_search::SearchUpdateBatch::default();
    let mut read = Vec::new();
    let mut skipped = Vec::new();
    let mut first_error = None;
    for message_id in targets {
        match search_entry_from_store(state, &message_id).await {
            Ok(Some(entry)) => batch.entries.push(entry),
            Ok(None) => batch.removed_message_ids.push(message_id.clone()),
            Err(error) => {
                first_error.get_or_insert(error);
                skipped.push(message_id);
                continue;
            }
        }
        read.push(message_id);
    }

    if let Err(error) = state.search.apply_batch(batch).await {
        skipped.extend(read);
        mark_for_reindex(state, &mut unrecorded, skipped).await;
        return Err(error.to_string());
    }

    let read: HashSet<_> = read.into_iter().collect();
    unrecorded.retain(|id| !read.contains(id));
    let done: Vec<_> = pending
        .into_iter()
        .filter(|mark| read.contains(&mark.message_id))
        .collect();
    let cleared = state.store.clear_search_reindex_pending(&done).await;

    match first_error {
        None => cleared.map_err(|error| {
            format!("failed to clear reindexed messages from the pending list: {error}")
        }),
        Some(error) => {
            let count = skipped.len();
            mark_for_reindex(state, &mut unrecorded, skipped).await;
            Err(format!(
                "{count} message(s) left for the next search reindex after a failed read: {error}"
            ))
        }
    }
}

async fn mark_for_reindex(
    state: &AppState,
    unrecorded: &mut HashSet<mxr_core::MessageId>,
    message_ids: Vec<mxr_core::MessageId>,
) {
    match state.store.mark_search_reindex_pending(&message_ids).await {
        Ok(_) => {
            for message_id in &message_ids {
                unrecorded.remove(message_id);
            }
        }
        Err(error) => {
            tracing::warn!(
                %error,
                messages = message_ids.len(),
                "failed to mark messages for a search reindex; retrying them from memory"
            );
            unrecorded.extend(message_ids);
        }
    }
}

async fn search_entry_from_store(
    state: &AppState,
    message_id: &mxr_core::MessageId,
) -> Result<Option<mxr_search::SearchIndexEntry>, String> {
    let Some(envelope) = state
        .store
        .get_envelope(message_id)
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let body = state
        .store
        .get_body(message_id)
        .await
        .map_err(|e| e.to_string())?;
    let reply_later = state
        .store
        .is_reply_later(message_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(mxr_search::SearchIndexEntry {
        envelope,
        body,
        reply_later,
    }))
}

pub(crate) async fn drain_search_reindex_pending(state: &AppState) -> bool {
    loop {
        match state.store.list_search_reindex_pending(1).await {
            Ok(pending) if pending.is_empty() => return true,
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, "failed to list messages waiting for a search reindex");
                return false;
            }
        }
        if let Err(error) = reindex_messages_in_search(state, &[]).await {
            tracing::warn!(%error, "search reindex failed; the messages stay marked for the next one");
            return false;
        }
    }
}

pub(crate) async fn search_loop(state: Arc<AppState>, mut shutdown_rx: watch::Receiver<bool>) {
    let notify = state.search_reindex_notify();
    loop {
        let caught_up = drain_search_reindex_pending(&state).await;
        tokio::select! {
            () = notify.notified() => {}
            () = tokio::time::sleep(RETRY), if !caught_up => {}
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow_and_update() {
                    break;
                }
            }
        }
    }
}

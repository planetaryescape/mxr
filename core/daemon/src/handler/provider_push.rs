use super::provider_call::{is_gone, rate_limit_wait, PROVIDER_MUTATION_TIMEOUT};
use super::search_reindex::{drain_search_reindex_pending, reindex_messages_in_search};
use super::LabelRefs;
use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId};
use mxr_core::{Label, MailSyncProvider, Mutation, MxrError};
use mxr_store::{MailChange, MessageChange, ProviderPush, QueuedPush};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{watch, OwnedMutexGuard};

const CHUNK: u32 = 8;
const ALL: u32 = u32::MAX;
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(300);

pub(crate) async fn run_loop(state: Arc<AppState>, mut shutdown_rx: watch::Receiver<bool>) {
    let notify = state.provider_push_notify();
    let mut held_back: HashMap<AccountId, Instant> = HashMap::new();
    loop {
        let (retry, ()) = tokio::join!(
            drain(&state, &mut held_back),
            drain_search_reindex_pending(&state),
        );
        tokio::select! {
            () = notify.notified() => {}
            () = tokio::time::sleep(retry.unwrap_or_default()), if retry.is_some() => {}
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow_and_update() {
                    break;
                }
            }
        }
    }
}

pub(crate) async fn drain(
    state: &AppState,
    held_back: &mut HashMap<AccountId, Instant>,
) -> Option<Duration> {
    let accounts = match state.store.accounts_with_queued_pushes().await {
        Ok(accounts) => accounts,
        Err(error) => {
            tracing::warn!(%error, "could not list changes waiting for the mail server");
            return Some(RETRY_FIRST);
        }
    };
    let now = Instant::now();
    held_back.retain(|_, until| *until > now);
    let ready = accounts
        .iter()
        .filter(|account| !held_back.contains_key(*account));
    let stopped = futures::future::join_all(ready.map(|account| async move {
        let wait = match drain_account(state, account).await {
            Ok(wait) => wait,
            Err(error) => {
                tracing::warn!(%account, %error, "could not send waiting changes");
                Some(Stop::Retry(RETRY_FIRST))
            }
        };
        (account.clone(), wait)
    }))
    .await;
    let mut waits: Vec<Duration> = held_back
        .values()
        .map(|until| until.saturating_duration_since(now))
        .collect();
    for (account, stop) in stopped {
        match stop {
            Some(Stop::RateLimited(wait)) => {
                held_back.insert(account, Instant::now() + wait);
                waits.push(wait);
            }
            Some(Stop::Retry(wait)) => waits.push(wait),
            None => {}
        }
    }
    waits.into_iter().min()
}

enum Stop {
    RateLimited(Duration),
    Retry(Duration),
}

async fn drain_account(state: &AppState, account: &AccountId) -> Result<Option<Stop>, String> {
    let provider = match state.get_provider(Some(account)) {
        Ok(provider) => provider,
        Err(error) => {
            let known = state
                .store
                .get_account(account)
                .await
                .map_err(|e| e.to_string())?;
            if known.is_none() {
                state
                    .store
                    .drop_queued_pushes(account)
                    .await
                    .map_err(|e| e.to_string())?;
                return Ok(None);
            }
            tracing::debug!(%account, %error, "waiting changes stay queued");
            return Ok(Some(Stop::Retry(RETRY_MAX)));
        }
    };
    let mut sent = false;
    loop {
        let guard = state.acquire_provider_operation(account).await;
        let waiting = state
            .store
            .queued_pushes(account, CHUNK)
            .await
            .map_err(|e| e.to_string())?;
        let stop = if waiting.is_empty() {
            None
        } else {
            sent = true;
            send_rows(state, provider.as_ref(), &waiting)
                .await?
                .map(|(queued, error)| stop_for(&queued, &error))
        };
        if stop.is_some() {
            return Ok(stop);
        }
        if waiting.is_empty() {
            if sent && !provider.mutates_labels_in_place() {
                state
                    .sync_engine
                    .sync_account(provider.as_ref())
                    .await
                    .map_err(|e| e.to_string())?;
            }
            return Ok(None);
        }
        drop(guard);
    }
}

fn stop_for(queued: &QueuedPush, error: &MxrError) -> Stop {
    match error {
        MxrError::RateLimited {
            retry_after_secs, ..
        } => Stop::RateLimited(rate_limit_wait(*retry_after_secs)),
        _ => Stop::Retry(
            RETRY_FIRST
                .saturating_mul(2u32.saturating_pow(queued.attempts.min(4)))
                .min(RETRY_MAX),
        ),
    }
}

pub(crate) async fn settle(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    _provider_guard: &OwnedMutexGuard<()>,
    message_id: &MessageId,
) -> Result<bool, String> {
    let waiting = state
        .store
        .queued_push(message_id)
        .await
        .map_err(|e| e.to_string())?;
    let Some(waiting) = waiting else {
        return Ok(false);
    };
    if let Some((_, error)) = send_rows(state, provider, std::slice::from_ref(&waiting)).await? {
        return Err(error.to_string());
    }
    if !provider.mutates_labels_in_place() {
        state
            .sync_engine
            .sync_account(provider)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

async fn send_rows(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    rows: &[QueuedPush],
) -> Result<Option<(QueuedPush, MxrError)>, String> {
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    let labels = state
        .store
        .list_labels_by_account(&first.push.account_id)
        .await
        .map_err(|e| e.to_string())?;
    let mut sent = Vec::new();
    let mut stopped = None;
    for queued in rows {
        match send(provider, &queued.push).await {
            Ok(()) => sent.push((
                queued.clone(),
                Some(local_change(provider, &labels, &queued.push)),
            )),
            Err(error) if is_refused(&error) => {
                report(
                    state,
                    queued,
                    "The mail server refused a change made here",
                    &error,
                )
                .await;
                sent.push((queued.clone(), None));
            }
            Err(error) => {
                if queued.attempts == 0 {
                    report(
                        state,
                        queued,
                        "The mail server did not take a change yet; it will be sent again",
                        &error,
                    )
                    .await;
                }
                state
                    .store
                    .fail_push(queued, &error.to_string())
                    .await
                    .map_err(|e| e.to_string())?;
                stopped = Some((queued.clone(), error));
                break;
            }
        }
    }
    let repaired = state
        .store
        .finish_pushes(&sent)
        .await
        .map_err(|e| e.to_string())?;
    if repaired {
        reindex_waiting(state).await;
    }
    Ok(stopped)
}

async fn send(provider: &dyn MailSyncProvider, push: &ProviderPush) -> Result<(), MxrError> {
    let mutation_id = uuid::Uuid::now_v7().to_string();
    let provider_message_id = &push.provider_id;
    if let Some(read) = push.read {
        send_one(
            provider,
            &mutation_id,
            Mutation::SetRead {
                provider_message_id: provider_message_id.clone(),
                read,
            },
        )
        .await?;
    }
    if !push.add.is_empty() || !push.remove.is_empty() {
        send_one(
            provider,
            &mutation_id,
            Mutation::ModifyLabels {
                provider_message_id: provider_message_id.clone(),
                add: push.add.clone(),
                remove: push.remove.clone(),
            },
        )
        .await?;
    }
    Ok(())
}

async fn send_one(
    provider: &dyn MailSyncProvider,
    mutation_id: &str,
    mutation: Mutation,
) -> Result<(), MxrError> {
    tokio::time::timeout(
        PROVIDER_MUTATION_TIMEOUT,
        provider.apply_mutation(mutation_id, &mutation),
    )
    .await
    .unwrap_or_else(|_| {
        Err(MxrError::Provider(format!(
            "no answer after {}s",
            PROVIDER_MUTATION_TIMEOUT.as_secs()
        )))
    })
}

fn is_refused(error: &MxrError) -> bool {
    matches!(error, MxrError::NotFound(_) | MxrError::Unsupported(_)) || is_gone(&error.to_string())
}

async fn report(state: &AppState, queued: &QueuedPush, summary: &str, error: &MxrError) {
    tracing::warn!(message_id = %queued.push.message_id, %error, "{summary}");
    if let Err(error) = state
        .store
        .insert_event(
            "warn",
            "mutation",
            summary,
            Some(&queued.push.account_id),
            Some(&format!("message={} error={error}", queued.push.message_id)),
        )
        .await
    {
        tracing::warn!(%error, "could not record a mail server refusal");
    }
}

fn local_change(
    provider: &dyn MailSyncProvider,
    labels: &[Label],
    push: &ProviderPush,
) -> MessageChange {
    let ids = |refs: &[String]| {
        if !provider.mutates_labels_in_place() {
            return Vec::new();
        }
        refs.iter()
            .filter_map(|reference| LabelRefs::ProviderIds.find(labels, reference))
            .map(|label| label.id.clone())
            .collect()
    };
    MessageChange {
        message_id: push.message_id.clone(),
        account_id: push.account_id.clone(),
        read: push.read,
        starred: None,
        add: ids(&push.add),
        remove: ids(&push.remove),
        log: None,
        push: None,
    }
}

pub(crate) async fn reassert_waiting(state: &AppState, provider: &dyn MailSyncProvider) {
    if let Err(error) = try_reassert_waiting(state, provider).await {
        tracing::warn!(account = %provider.account_id(), %error,
            "could not put back changes the mail server has not seen yet");
    }
}

async fn try_reassert_waiting(
    state: &AppState,
    provider: &dyn MailSyncProvider,
) -> Result<(), sqlx::Error> {
    let account = provider.account_id();
    let waiting = state.store.queued_pushes(account, ALL).await?;
    if waiting.is_empty() {
        return Ok(());
    }
    let labels = state.store.list_labels_by_account(account).await?;
    state
        .store
        .apply_mail_change(&MailChange {
            messages: waiting
                .iter()
                .map(|queued| local_change(provider, &labels, &queued.push))
                .collect(),
            ..Default::default()
        })
        .await?;
    reindex_waiting(state).await;
    Ok(())
}

async fn reindex_waiting(state: &AppState) {
    if let Err(error) = reindex_messages_in_search(state, &[]).await {
        tracing::warn!(%error, "search reindex failed; the messages stay marked for the next one");
    }
}

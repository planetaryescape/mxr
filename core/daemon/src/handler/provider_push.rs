mod send;

use super::provider_call::rate_limit_wait;
use super::search_reindex::reindex_messages_in_search;
use crate::state::AppState;
use mxr_core::id::{AccountId, MessageId};
use mxr_core::{MailSyncProvider, MxrError};
use mxr_store::{MailChange, QueuedPush};
use send::{local_change, send_rows};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{watch, OwnedMutexGuard};
use tokio::task::JoinSet;

const CHUNK: u32 = 8;
const ALL: u32 = u32::MAX;
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(300);

pub(crate) async fn run_loop(state: Arc<AppState>, mut shutdown_rx: watch::Receiver<bool>) {
    let notify = state.provider_push_notify();
    let mut sender = Sender::new(state);
    loop {
        sender.start().await;
        let wait = sender.next_wait();
        tokio::select! {
            () = notify.notified() => sender.wake(),
            () = sender.finish_one(), if sender.is_busy() => {}
            () = tokio::time::sleep(wait.unwrap_or_default()), if wait.is_some() => {}
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow_and_update() {
                    break;
                }
            }
        }
    }
}

pub(crate) struct Sender {
    state: Arc<AppState>,
    running: JoinSet<Option<Stop>>,
    accounts: HashMap<tokio::task::Id, AccountId>,
    waits: HashMap<AccountId, Wait>,
    list_again: Option<Instant>,
}

struct Wait {
    until: Instant,
    told_by_server: bool,
}

impl Sender {
    pub(crate) fn new(state: Arc<AppState>) -> Self {
        Self {
            state,
            running: JoinSet::new(),
            accounts: HashMap::new(),
            waits: HashMap::new(),
            list_again: None,
        }
    }

    async fn start(&mut self) {
        let accounts = match self.state.store.accounts_with_queued_pushes().await {
            Ok(accounts) => accounts,
            Err(error) => {
                tracing::warn!(%error, "could not list changes waiting for the mail server");
                self.list_again = Some(Instant::now() + RETRY_FIRST);
                return;
            }
        };
        self.list_again = None;
        let now = Instant::now();
        self.waits.retain(|_, wait| wait.until > now);
        for account in accounts {
            if self.waits.contains_key(&account)
                || self.accounts.values().any(|running| *running == account)
            {
                continue;
            }
            let state = self.state.clone();
            let sending = account.clone();
            let task = self.running.spawn(async move {
                match drain_account(&state, &sending).await {
                    Ok(stop) => stop,
                    Err(error) => {
                        tracing::warn!(account = %sending, %error, "could not send waiting changes");
                        Some(Stop::Retry(RETRY_FIRST))
                    }
                }
            });
            self.accounts.insert(task.id(), account);
        }
    }

    fn is_busy(&self) -> bool {
        !self.running.is_empty()
    }

    async fn finish_one(&mut self) {
        let Some(joined) = self.running.join_next_with_id().await else {
            return;
        };
        let (id, stop) = match joined {
            Ok(finished) => finished,
            Err(error) => {
                tracing::error!(%error, "sending waiting changes stopped");
                (error.id(), Some(Stop::Retry(RETRY_MAX)))
            }
        };
        let Some(account) = self.accounts.remove(&id) else {
            return;
        };
        let (wait, told_by_server) = match stop {
            Some(Stop::RateLimited(wait)) => (wait, true),
            Some(Stop::Retry(wait)) => (wait, false),
            None => return,
        };
        self.waits.insert(
            account,
            Wait {
                until: Instant::now() + wait,
                told_by_server,
            },
        );
    }

    pub(crate) fn wake(&mut self) {
        self.waits.retain(|_, wait| wait.told_by_server);
    }

    pub(crate) fn next_wait(&self) -> Option<Duration> {
        self.waits
            .values()
            .map(|wait| wait.until)
            .chain(self.list_again)
            .min()
            .map(|until| until.saturating_duration_since(Instant::now()))
    }

    #[cfg(test)]
    pub(crate) async fn run_until_idle(&mut self) {
        self.start().await;
        while self.is_busy() {
            self.finish_one().await;
        }
    }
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
        if waiting.is_empty() {
            if sent && !provider.mutates_labels_in_place() {
                sync_now(state, provider.as_ref())
                    .await
                    .map_err(|e| e.to_string())?;
            }
            return Ok(None);
        }
        sent = true;
        if let Some((queued, error)) = send_rows(state, provider.as_ref(), &waiting).await? {
            return Ok(Some(stop_for(&queued, &error)));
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
        sync_now(state, provider).await.map_err(|e| e.to_string())?;
    }
    Ok(true)
}

async fn sync_now(state: &AppState, provider: &dyn MailSyncProvider) -> Result<(), MxrError> {
    state.sync_engine.sync_account(provider).await?;
    reassert_waiting(state, provider).await;
    Ok(())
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

use crate::handler::{available_disk_bytes, materialize_attachment_capped, Materialized};
use crate::state::AppState;
use mxr_core::id::{AccountId, AttachmentId, MessageId};
use mxr_core::MxrError;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

const STARTUP_DELAY: Duration = Duration::from_secs(15);
const IDLE_WAIT: Duration = Duration::from_secs(60);
const BUSY_WAIT: Duration = Duration::from_secs(5);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const ACCOUNT_PAUSE: Duration = Duration::from_secs(5 * 60);
const FIRST_RETRY: Duration = Duration::from_secs(10 * 60);
const LONGEST_RETRY: Duration = Duration::from_secs(24 * 60 * 60);
const FAILURES_BEFORE_PAUSE: u32 = 5;

#[derive(Debug, Clone, Copy)]
struct Limits {
    batch: u32,
    gap: Duration,
    disk_reserve_bytes: u64,
}

const LIMITS: Limits = Limits {
    batch: 20,
    gap: Duration::from_millis(500),
    disk_reserve_bytes: 2 * 1024 * 1024 * 1024,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Next {
    Idle,
    Busy,
    More,
}

struct Retry {
    failures: u32,
    at: Instant,
}

struct Downloader {
    limits: Limits,
    cache_checked: bool,
    low_disk: bool,
    low_disk_reported: bool,
    retries: HashMap<AttachmentId, Retry>,
    paused: HashMap<AccountId, Instant>,
}

pub(crate) async fn run_loop(state: Arc<AppState>, mut shutdown: watch::Receiver<bool>) {
    let mut downloader = Downloader::new(LIMITS);
    let work = async {
        tokio::time::sleep(STARTUP_DELAY).await;
        loop {
            let wait = match downloader.run_pass(&state).await {
                Ok(Next::More) => continue,
                Ok(Next::Busy) => BUSY_WAIT,
                Ok(Next::Idle) => IDLE_WAIT,
                Err(error) => {
                    tracing::warn!(%error, "attachment download pass failed");
                    IDLE_WAIT
                }
            };
            tokio::time::sleep(wait).await;
        }
    };
    tokio::select! {
        () = work => {}
        _ = shutdown.wait_for(|stopping| *stopping) => {
            tracing::info!("Attachment download loop exiting: shutdown requested");
        }
    }
}

impl Downloader {
    fn new(limits: Limits) -> Self {
        Self {
            limits,
            cache_checked: false,
            low_disk: false,
            low_disk_reported: false,
            retries: HashMap::new(),
            paused: HashMap::new(),
        }
    }

    async fn run_pass(&mut self, state: &AppState) -> Result<Next, MxrError> {
        if state.is_restore_pending() {
            return Ok(Next::Idle);
        }
        let mut next = Next::Idle;
        if crate::handler::normalise_missing_utc_invites(state, None, 50).await > 0 {
            next = Next::More;
        }
        if !state.config_snapshot().general.auto_download_attachments {
            *self = Self::new(self.limits);
            return Ok(next);
        }
        let now = Instant::now();
        self.paused.retain(|_, until| *until > now);
        let accounts = state.store.list_accounts().await.map_err(store_error)?;
        let enabled_accounts: Vec<_> = accounts
            .into_iter()
            .filter(|account| account.enabled)
            .collect();
        for account in &enabled_accounts {
            if self.paused.contains_key(&account.id)
                || state.sync_provider_for_account(&account.id).is_none()
                || last_sync_failed(state, &account.id).await?
            {
                continue;
            }
            if state.try_acquire_provider_operation(&account.id).is_some()
                && crate::handler::rehydrate_attachment_only_invites(state, Some(&account.id), 10)
                    .await
                    > 0
            {
                next = Next::More;
            }
        }
        if !self.cache_checked {
            forget_missing_files(state).await?;
            self.cache_checked = true;
        }
        self.low_disk = false;
        for account in enabled_accounts {
            next = next.max(self.download_for_account(state, &account.id).await?);
        }
        if self.low_disk && !self.low_disk_reported {
            report_low_disk(state, self.limits.disk_reserve_bytes).await;
        }
        self.low_disk_reported = self.low_disk;
        Ok(next)
    }

    async fn download_for_account(
        &mut self,
        state: &AppState,
        account_id: &AccountId,
    ) -> Result<Next, MxrError> {
        let now = Instant::now();
        self.paused.retain(|_, until| *until > now);
        if self.paused.contains_key(account_id) {
            return Ok(Next::Idle);
        }
        if state.sync_provider_for_account(account_id).is_none() {
            return Ok(Next::Idle);
        }
        if last_sync_failed(state, account_id).await? {
            return Ok(Next::Idle);
        }
        if state.try_acquire_provider_operation(account_id).is_none() {
            return Ok(Next::Busy);
        }

        let not_due = self
            .retries
            .iter()
            .filter(|(_, retry)| retry.at > now)
            .map(|(attachment_id, _)| attachment_id.clone())
            .collect::<Vec<_>>();
        let wanted = state
            .store
            .attachments_to_download(account_id, &not_due, self.limits.batch)
            .await
            .map_err(store_error)?;
        if wanted.is_empty() {
            return Ok(Next::Idle);
        }

        let mut downloaded = Vec::<MessageId>::new();
        let mut failed = 0_u32;
        let mut consecutive_failures = 0_u32;
        let mut next = Next::More;
        for item in wanted {
            let Some(room) = self.disk_room(state, item.size_bytes) else {
                next = Next::Idle;
                break;
            };
            if last_sync_failed(state, account_id).await? {
                next = Next::Idle;
                break;
            }
            if state.try_acquire_provider_operation(account_id).is_none() {
                next = Next::Busy;
                break;
            }
            let result = tokio::time::timeout(
                DOWNLOAD_TIMEOUT,
                materialize_attachment_capped(
                    state,
                    &item.message_id,
                    &item.attachment_id,
                    Some(room),
                ),
            )
            .await
            .unwrap_or_else(|_| {
                Err(MxrError::Provider(
                    "attachment download timed out".to_string(),
                ))
            });
            match result {
                Ok(Materialized::Written { .. }) => {
                    consecutive_failures = 0;
                    self.retries.remove(&item.attachment_id);
                    if downloaded.last() != Some(&item.message_id) {
                        downloaded.push(item.message_id);
                    }
                }
                Ok(Materialized::TooLarge { bytes }) => {
                    state
                        .store
                        .set_attachment_size(
                            &item.attachment_id.as_str(),
                            i64::try_from(bytes).unwrap_or(i64::MAX),
                        )
                        .await
                        .map_err(store_error)?;
                }
                Err(
                    error @ MxrError::RateLimited {
                        retry_after_secs, ..
                    },
                ) => {
                    let wait = Duration::from_secs(
                        crate::loops::next_backoff_secs(0, &error).max(retry_after_secs),
                    );
                    self.pause(account_id, wait, &error);
                    next = Next::Idle;
                    break;
                }
                Err(error @ MxrError::ProviderAuth(_)) => {
                    self.pause(account_id, ACCOUNT_PAUSE, &error);
                    next = Next::Idle;
                    break;
                }
                Err(error) => {
                    failed += 1;
                    tracing::debug!(
                        message = %item.message_id,
                        attachment = %item.attachment_id,
                        %error,
                        "attachment download failed; it will be retried"
                    );
                    self.retry_later(item.attachment_id);
                    if !matches!(error, MxrError::NotFound(_)) {
                        consecutive_failures += 1;
                    }
                    if consecutive_failures >= FAILURES_BEFORE_PAUSE {
                        self.pause(account_id, ACCOUNT_PAUSE, &error);
                        next = Next::Idle;
                        break;
                    }
                }
            }
            tokio::time::sleep(self.limits.gap).await;
        }

        if !downloaded.is_empty() || failed > 0 {
            tracing::info!(
                account = %account_id,
                messages = downloaded.len(),
                failed,
                "downloaded attachments in the background"
            );
        }
        Ok(next)
    }

    fn pause(&mut self, account_id: &AccountId, wait: Duration, error: &MxrError) {
        tracing::warn!(
            account = %account_id,
            wait_secs = wait.as_secs(),
            %error,
            "attachment downloads paused for this account"
        );
        self.paused
            .insert(account_id.clone(), Instant::now() + wait);
    }

    fn retry_later(&mut self, attachment_id: AttachmentId) {
        let retry = self.retries.entry(attachment_id).or_insert_with(|| Retry {
            failures: 0,
            at: Instant::now(),
        });
        let wait = FIRST_RETRY
            .saturating_mul(2_u32.saturating_pow(retry.failures))
            .min(LONGEST_RETRY);
        retry.failures = retry.failures.saturating_add(1);
        retry.at = Instant::now() + wait;
    }

    fn disk_room(&mut self, state: &AppState, size_bytes: u64) -> Option<u64> {
        let room = match available_disk_bytes(&state.attachment_dir()) {
            Ok(available) => available.saturating_sub(self.limits.disk_reserve_bytes),
            Err(error) => {
                tracing::warn!(%error, "could not read free disk space; attachment downloads wait");
                return None;
            }
        };
        if room == 0 || size_bytes > room {
            self.low_disk = true;
            return None;
        }
        Some(room)
    }
}

pub(crate) struct KeepUntilDownloaded {
    store: Arc<mxr_store::Store>,
    account_id: AccountId,
}

impl KeepUntilDownloaded {
    pub(crate) fn new(store: Arc<mxr_store::Store>, account_id: AccountId) -> Self {
        Self { store, account_id }
    }
}

impl std::fmt::Debug for KeepUntilDownloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeepUntilDownloaded")
            .field("account_id", &self.account_id)
            .finish_non_exhaustive()
    }
}

#[async_trait::async_trait]
impl mxr_provider_pop3::DeleteHold for KeepUntilDownloaded {
    async fn held(&self, uidls: &BTreeSet<String>) -> Result<BTreeSet<String>, MxrError> {
        self.store
            .messages_missing_attachments(&self.account_id, uidls)
            .await
            .map_err(store_error)
    }
}

async fn last_sync_failed(state: &AppState, account_id: &AccountId) -> Result<bool, MxrError> {
    Ok(state
        .store
        .get_sync_runtime_status(account_id)
        .await
        .map_err(store_error)?
        .is_some_and(|status| status.consecutive_failures > 0))
}

async fn report_low_disk(state: &AppState, reserve_bytes: u64) {
    tracing::warn!(reserve_bytes, "attachment downloads paused: low disk space");
    if let Err(error) = state
        .store
        .insert_event(
            "warn",
            "attachments",
            "Attachment downloads paused: low disk space",
            None,
            Some(&format!("reserve_bytes={reserve_bytes}")),
        )
        .await
    {
        tracing::warn!(%error, "could not record the low disk space event");
    }
}

async fn forget_missing_files(state: &AppState) -> Result<(), MxrError> {
    let root_can_be_checked = state
        .attachment_dir()
        .parent()
        .is_some_and(std::path::Path::exists);
    if !root_can_be_checked {
        return Ok(());
    }
    let cached = state
        .store
        .cached_attachments()
        .await
        .map_err(store_error)?;
    let missing = tokio::task::spawn_blocking(move || {
        cached
            .into_iter()
            .filter(|attachment| matches!(attachment.path.try_exists(), Ok(false)))
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|error| MxrError::Store(error.to_string()))?;
    for attachment in &missing {
        state
            .store
            .forget_cached_attachment(&attachment.row_id, &attachment.path)
            .await
            .map_err(store_error)?;
    }
    if !missing.is_empty() {
        tracing::info!(
            files = missing.len(),
            "cached attachments are gone from disk and will be downloaded again"
        );
    }
    Ok(())
}

fn store_error(error: sqlx::Error) -> MxrError {
    MxrError::Store(error.to_string())
}

#[cfg(test)]
mod tests;

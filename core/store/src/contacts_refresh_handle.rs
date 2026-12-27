use crate::Store;
use mxr_core::id::AccountId;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, mpsc, oneshot, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::Duration;

/// Debounce window after the most recent enqueue before the worker
/// actually runs `refresh_contacts`. Coalesces a burst of sync ticks
/// during heavy traffic into a single refresh — the user pays the
/// writer cost once per quiet period instead of once per sync tick.
const DEBOUNCE: Duration = Duration::from_secs(10);
const SOON: Duration = Duration::from_millis(100);

#[derive(Clone)]
pub struct ContactsRefreshHandle {
    tx: mpsc::Sender<ContactsRefreshCommand>,
    refreshed: broadcast::Sender<()>,
}

enum ContactsRefreshCommand {
    Enqueue {
        account_ids: Vec<AccountId>,
        soon: bool,
        resp: oneshot::Sender<Result<(), String>>,
    },
    Shutdown {
        resp: oneshot::Sender<()>,
    },
}

impl ContactsRefreshHandle {
    pub fn start(store: Arc<Store>, background_db: Arc<Semaphore>) -> (Self, JoinHandle<()>) {
        Self::start_with_debounce(store, background_db, DEBOUNCE)
    }

    fn start_with_debounce(
        store: Arc<Store>,
        background_db: Arc<Semaphore>,
        debounce_window: Duration,
    ) -> (Self, JoinHandle<()>) {
        let (tx, mut rx) = mpsc::channel(16);
        let (refreshed, _) = broadcast::channel(4);
        let refreshed_tx = refreshed.clone();
        let pending = Arc::new(Mutex::new(HashSet::<AccountId>::new()));
        let handle = tokio::spawn({
            let pending = pending.clone();
            async move {
                let mut debounce: Option<tokio::time::Instant> = None;
                let mut hurried = false;
                loop {
                    if let Some(deadline) = debounce {
                        tokio::select! {
                            biased;
                            command = rx.recv() => match command {
                                Some(ContactsRefreshCommand::Enqueue { account_ids, soon, resp }) => {
                                    if let Ok(mut pending) = pending.lock() {
                                        pending.extend(account_ids);
                                    }
                                    let _ = resp.send(Ok(()));
                                    let now = tokio::time::Instant::now();
                                    debounce = Some(if soon {
                                        deadline.min(now + SOON)
                                    } else if hurried {
                                        deadline
                                    } else {
                                        now + debounce_window
                                    });
                                    hurried |= soon;
                                }
                                Some(ContactsRefreshCommand::Shutdown { resp }) => {
                                    let _ = resp.send(());
                                    return;
                                }
                                None => return,
                            },
                            _ = tokio::time::sleep_until(deadline) => {
                                debounce = None;
                                let drained = pending
                                    .lock()
                                    .map(|mut pending| pending.drain().collect::<Vec<_>>())
                                    .unwrap_or_default();
                                if drained.is_empty() {
                                    continue;
                                }
                                let _bg_permit = background_db.acquire().await;
                                match store.refresh_contacts().await {
                                    Ok(_) => {
                                        let _ = refreshed_tx.send(());
                                    }
                                    Err(error) => {
                                        tracing::warn!(%error, "contacts refresh failed");
                                    }
                                }
                            }
                        }
                    } else {
                        match rx.recv().await {
                            Some(ContactsRefreshCommand::Enqueue {
                                account_ids,
                                soon,
                                resp,
                            }) => {
                                if let Ok(mut pending) = pending.lock() {
                                    pending.extend(account_ids);
                                }
                                let _ = resp.send(Ok(()));
                                hurried = soon;
                                debounce = Some(
                                    tokio::time::Instant::now()
                                        + if soon { SOON } else { debounce_window },
                                );
                            }
                            Some(ContactsRefreshCommand::Shutdown { resp }) => {
                                let _ = resp.send(());
                                return;
                            }
                            None => return,
                        }
                    }
                }
            }
        });
        (Self { tx, refreshed }, handle)
    }

    /// Wakes once for each refresh that committed. A refresh that failed
    /// sends nothing.
    pub fn subscribe_refreshed(&self) -> broadcast::Receiver<()> {
        self.refreshed.subscribe()
    }

    pub async fn enqueue_accounts(&self, account_ids: &[AccountId]) -> Result<(), String> {
        self.enqueue(account_ids, false).await
    }

    pub async fn enqueue_soon(&self, account_id: &AccountId) -> Result<(), String> {
        self.enqueue(std::slice::from_ref(account_id), true).await
    }

    async fn enqueue(&self, account_ids: &[AccountId], soon: bool) -> Result<(), String> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(ContactsRefreshCommand::Enqueue {
                account_ids: account_ids.to_vec(),
                soon,
                resp: resp_tx,
            })
            .await
            .map_err(|_| "contacts refresh worker unavailable".to_string())?;
        resp_rx
            .await
            .map_err(|_| "contacts refresh worker stopped".to_string())?
    }

    pub async fn request_shutdown(&self) -> Result<(), String> {
        let (resp_tx, resp_rx) = oneshot::channel();
        self.tx
            .send(ContactsRefreshCommand::Shutdown { resp: resp_tx })
            .await
            .map_err(|_| "contacts refresh worker unavailable".to_string())?;
        resp_rx
            .await
            .map_err(|_| "contacts refresh worker stopped".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    #[tokio::test]
    async fn a_committed_refresh_wakes_subscribers_once_per_burst() {
        let store = Arc::new(Store::in_memory().await.expect("in-memory store"));
        let (handle, worker) = ContactsRefreshHandle::start_with_debounce(
            store,
            Arc::new(Semaphore::new(1)),
            Duration::from_millis(20),
        );
        let mut refreshed = handle.subscribe_refreshed();

        handle
            .enqueue_accounts(&[AccountId::new()])
            .await
            .expect("enqueued");
        handle
            .enqueue_accounts(&[AccountId::new()])
            .await
            .expect("enqueued");

        tokio::time::timeout(Duration::from_secs(5), refreshed.recv())
            .await
            .expect("a refresh is announced")
            .expect("channel open");
        assert!(
            tokio::time::timeout(Duration::from_millis(200), refreshed.recv())
                .await
                .is_err()
        );

        handle.request_shutdown().await.expect("shutdown");
        worker.await.expect("worker joins");
    }

    #[tokio::test]
    async fn a_send_is_counted_at_once_and_later_mail_does_not_put_it_off() {
        let store = Arc::new(Store::in_memory().await.expect("in-memory store"));
        let (handle, worker) = ContactsRefreshHandle::start_with_debounce(
            store,
            Arc::new(Semaphore::new(1)),
            Duration::from_secs(600),
        );
        let mut refreshed = handle.subscribe_refreshed();
        let account = AccountId::new();

        handle
            .enqueue_accounts(std::slice::from_ref(&account))
            .await
            .expect("enqueued");
        handle.enqueue_soon(&account).await.expect("enqueued");
        handle
            .enqueue_accounts(std::slice::from_ref(&account))
            .await
            .expect("enqueued");

        tokio::time::timeout(Duration::from_secs(5), refreshed.recv())
            .await
            .expect("the send does not wait for the quiet period")
            .expect("channel open");

        handle.request_shutdown().await.expect("shutdown");
        worker.await.expect("worker joins");
    }
}

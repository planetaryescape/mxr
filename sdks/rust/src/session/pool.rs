use super::{bounded, Answer, Link, Work};
use crate::connection::IpcConnection;
use crate::error::Error;
use crate::types::ArchiveWorkspaceData;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch, OwnedSemaphorePermit, Semaphore};

const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

struct PooledCall {
    workspace: Option<ArchiveWorkspaceData>,
    work: Work,
    reply: oneshot::Sender<Result<Answer, Error>>,
    _permit: OwnedSemaphorePermit,
}

pub(super) struct ReadPool {
    semaphore: Arc<Semaphore>,
    idle: Arc<Mutex<Vec<mpsc::Sender<PooledCall>>>>,
    reset: watch::Sender<u64>,
}

impl ReadPool {
    pub(super) fn new(link: Arc<Link>, count: usize) -> Self {
        let count = count.max(1);
        let semaphore = Arc::new(Semaphore::new(count));
        let (reset, reset_rx) = watch::channel(0u64);
        let mut senders = Vec::with_capacity(count);
        let idle = Arc::new(Mutex::new(Vec::with_capacity(count)));
        for _ in 0..count {
            let (tx, rx) = mpsc::channel(1);
            senders.push(tx.clone());
            tokio::spawn(slot_loop(
                link.clone(),
                tx,
                rx,
                idle.clone(),
                reset_rx.clone(),
            ));
        }
        *idle.lock().unwrap_or_else(PoisonError::into_inner) = senders;
        Self {
            semaphore,
            idle,
            reset,
        }
    }

    pub(super) fn reset(&self) {
        self.reset
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    pub(super) async fn call(
        &self,
        workspace: Option<ArchiveWorkspaceData>,
        work: Work,
    ) -> Option<Result<Answer, Error>> {
        let permit = self.semaphore.clone().acquire_owned().await.ok()?;
        let tx = self
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()?;
        let (reply, answer) = oneshot::channel();
        let call = PooledCall {
            workspace,
            work,
            reply,
            _permit: permit,
        };
        if tx.send(call).await.is_err() {
            return None;
        }
        answer.await.ok()
    }
}

fn return_slot(idle: &Mutex<Vec<mpsc::Sender<PooledCall>>>, tx: &mpsc::Sender<PooledCall>) {
    idle.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(tx.clone());
}

async fn drain_idle(connection: &mut Option<IpcConnection>) -> Result<(), ()> {
    let Some(connection) = connection.as_mut() else {
        return std::future::pending().await;
    };
    match connection.next_event().await {
        Ok(_) => Ok(()),
        Err(_) => Err(()),
    }
}

async fn slot_loop(
    link: Arc<Link>,
    self_tx: mpsc::Sender<PooledCall>,
    mut rx: mpsc::Receiver<PooledCall>,
    idle: Arc<Mutex<Vec<mpsc::Sender<PooledCall>>>>,
    mut reset: watch::Receiver<u64>,
) {
    let mut connection: Option<IpcConnection> = None;
    let mut seen_reset = *reset.borrow();
    loop {
        let call = tokio::select! {
            changed = reset.changed() => {
                if changed.is_err() {
                    break;
                }
                seen_reset = *reset.borrow_and_update();
                connection = None;
                continue;
            }
            call = rx.recv() => match call {
                Some(call) => call,
                None => break,
            },
            drained = drain_idle(&mut connection), if connection.is_some() => {
                if drained.is_err() {
                    connection = None;
                }
                continue;
            }
            () = tokio::time::sleep(POOL_IDLE_TIMEOUT), if connection.is_some() => {
                connection = None;
                continue;
            }
        };

        let current_reset = *reset.borrow_and_update();
        if current_reset != seen_reset {
            seen_reset = current_reset;
            connection = None;
        }

        if call.reply.is_closed() {
            return_slot(&idle, &self_tx);
            drop(call._permit);
            continue;
        }

        if connection.is_none() {
            match bounded(link.timeout, link.connect()).await {
                Ok(opened) => connection = Some(opened),
                Err(Error::SelectionChanged) => {
                    let _ = call.reply.send(Err(Error::SelectionChanged));
                    return_slot(&idle, &self_tx);
                    drop(call._permit);
                    continue;
                }
                Err(_) => {
                    return_slot(&idle, &self_tx);
                    drop(call._permit);
                    continue;
                }
            }
        }

        let Some(conn) = connection.as_mut() else {
            return_slot(&idle, &self_tx);
            drop(call._permit);
            continue;
        };
        let result = bounded(
            link.timeout,
            link.perform(conn, &call.work, call.workspace.as_ref(), |_| {}),
        )
        .await;
        if !(result.is_ok() || matches!(&result, Err(Error::Daemon { .. }))) {
            connection = None;
        }
        let _ = call.reply.send(result);
        return_slot(&idle, &self_tx);
        drop(call._permit);
    }
}

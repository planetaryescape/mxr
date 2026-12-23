use super::{bounded, Call, ConnectionState, Event, Link, ReadPool, Shared, Work};
use crate::connection::{ClientError, IpcConnection};
use crate::error::Error;
use mxr_protocol::{classify_request, IpcPayload, Request, RequestClass};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::time::sleep;

const RETRY_PAUSE: Duration = Duration::from_secs(2);

struct SelectionChanged;

struct Worker {
    link: Arc<Link>,
    shared: Arc<Shared>,
    pool: Option<Arc<ReadPool>>,
    connection: IpcConnection,
    /// False once the connection failed. It stays until its replacement has
    /// taken over the draft attachments the user reviewed on it.
    alive: bool,
    /// When the current outage began. One outage spans every failed attempt.
    down_since: Option<Instant>,
}

pub(super) async fn run(
    link: Arc<Link>,
    shared: Arc<Shared>,
    pool: Option<Arc<ReadPool>>,
    connection: Option<IpcConnection>,
    mut queue: mpsc::UnboundedReceiver<Call>,
) {
    let connection = match connection {
        Some(connection) => Ok(connection),
        None => first_connection(&link, &shared, &mut queue).await,
    };
    let ended = match connection {
        Ok(connection) => {
            let mut worker = Worker {
                link,
                shared: shared.clone(),
                pool: pool.clone(),
                connection,
                alive: true,
                down_since: None,
            };
            worker.serve(&mut queue).await
        }
        Err(ended) => ended,
    };
    if let Some(SelectionChanged) = ended.err() {
        shared.set_connected(false);
        if let Some(pool) = &pool {
            pool.reset();
        }
        queue.close();
        while let Ok(call) = queue.try_recv() {
            let _ = call.reply.send(Err(Error::SelectionChanged));
        }
        shared.emit(Event::Connection(ConnectionState::SelectionChanged));
    }
}

async fn first_connection(
    link: &Link,
    shared: &Shared,
    queue: &mut mpsc::UnboundedReceiver<Call>,
) -> Result<IpcConnection, Result<(), SelectionChanged>> {
    let since = Instant::now();
    loop {
        if link.selection_changed().await {
            return Err(Err(SelectionChanged));
        }
        match link.open().await {
            Ok(connection) => return Ok(link.greet(shared, connection).await),
            Err(error) => {
                if link.selection_changed().await {
                    return Err(Err(SelectionChanged));
                }
                report_loss(shared, since, error.to_string());
            }
        }
        while let Ok(call) = queue.try_recv() {
            let _ = call
                .reply
                .send(Err(Error::unavailable("daemon not connected")));
        }
        sleep(RETRY_PAUSE).await;
        if queue.is_closed() {
            return Err(Ok(()));
        }
    }
}

fn report_loss(shared: &Shared, since: Instant, reason: String) {
    shared.emit(Event::Connection(ConnectionState::Reconnecting {
        since,
        reason,
    }));
}

/// Reading twice changes nothing, so a read may run again on a new connection.
pub(super) fn may_repeat(work: &Work) -> bool {
    let Work::Command(command) = work else {
        return false;
    };
    match Request::from(command.as_ref().clone()) {
        Request::ExportRecords { .. } => false,
        Request::GetHtmlImageAssets { .. }
        | Request::GetAttachmentTransferMetadata { .. }
        | Request::ReadAttachmentChunk { .. }
        | Request::ReadInlineImage { .. } => true,
        request => classify_request(&request) == RequestClass::Read,
    }
}

impl Worker {
    async fn serve(
        &mut self,
        queue: &mut mpsc::UnboundedReceiver<Call>,
    ) -> Result<(), SelectionChanged> {
        loop {
            self.check_selection().await?;
            tokio::select! {
                call = queue.recv() => match call {
                    Some(call) => self.answer(call).await?,
                    None => return Ok(()),
                },
                idle = read_event(&mut self.connection, self.alive) => match idle {
                    Ok(event) => {
                        if let Some(event) = event {
                            self.shared.emit_daemon(event);
                        }
                    }
                    Err(error) => {
                        self.check_selection().await?;
                        self.mark_down();
                        if let Err(error) = self.reconnect(error).await? {
                            self.report_loss(error.to_string());
                            sleep(RETRY_PAUSE).await;
                        }
                    }
                },
            }
        }
    }

    async fn answer(&mut self, call: Call) -> Result<(), SelectionChanged> {
        let Call {
            workspace,
            work,
            reply,
        } = call;
        let may_repeat = may_repeat(&work);
        if may_repeat && reply.is_closed() {
            return Ok(());
        }
        if !self.alive {
            match self.reconnect("connection is down".into()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    self.report_loss(error.to_string());
                    let _ = reply.send(Err(error));
                    return Ok(());
                }
                Err(SelectionChanged) => {
                    let _ = reply.send(Err(Error::SelectionChanged));
                    return Err(SelectionChanged);
                }
            }
        }
        let workspace = workspace.or_else(|| self.shared.lock().workspace.clone());
        let mut result = self.perform(&work, workspace.as_ref()).await;

        let retry = matches!(&result, Err(error) if may_repeat && error.lost_connection());
        if retry {
            let reconnected = self
                .reconnect("connection failed; retrying a safe read".into())
                .await;
            result = match reconnected {
                Ok(Ok(())) => self.perform(&work, workspace.as_ref()).await,
                Ok(Err(error)) => {
                    self.report_loss(error.to_string());
                    Err(error)
                }
                Err(SelectionChanged) => {
                    let _ = reply.send(Err(Error::SelectionChanged));
                    return Err(SelectionChanged);
                }
            };
        }
        let timed_out = matches!(result, Err(Error::Timeout { .. }));
        let reconnected = if timed_out {
            self.mark_down();
            self.reconnect("request timed out; reconnecting without replay".into())
                .await
                .map(|_| ())
        } else {
            Ok(())
        };
        let _ = reply.send(result);
        reconnected
    }

    async fn perform(
        &mut self,
        work: &Work,
        workspace: Option<&crate::types::ArchiveWorkspaceData>,
    ) -> Result<super::Answer, Error> {
        let result = bounded(
            self.link.timeout,
            self.link
                .perform(&mut self.connection, work, workspace, |event| {
                    self.shared.emit_daemon(event);
                }),
        )
        .await;
        if matches!(&result, Err(error) if error.lost_connection()) {
            self.mark_down();
        }
        result
    }

    fn mark_down(&mut self) {
        self.alive = false;
        self.shared.set_connected(false);
        if let Some(pool) = &self.pool {
            pool.reset();
        }
    }

    fn report_loss(&mut self, reason: String) {
        let since = *self.down_since.get_or_insert_with(Instant::now);
        report_loss(&self.shared, since, reason);
    }

    /// Replace the connection. The outer error ends the session.
    async fn reconnect(&mut self, reason: String) -> Result<Result<(), Error>, SelectionChanged> {
        self.check_selection().await?;
        self.mark_down();
        if self.down_since.is_none() {
            self.report_loss(reason);
        }
        let opened = self.link.open().await;
        self.check_selection().await?;
        let mut fresh = match opened {
            Ok(fresh) => fresh,
            Err(error) => return Ok(Err(error)),
        };
        if let Err(error) = fresh.retain_draft_attachment_previews_from(&mut self.connection) {
            return Ok(Err(error.into()));
        }
        self.connection = fresh;
        self.alive = true;
        self.down_since = None;
        self.link.connected(&self.shared, &self.connection);
        Ok(Ok(()))
    }

    async fn check_selection(&mut self) -> Result<(), SelectionChanged> {
        if self.link.selection_changed().await {
            return Err(SelectionChanged);
        }
        Ok(())
    }
}

/// Read one frame while no call is in flight. Dropping the future keeps a
/// partly read frame.
async fn read_event(
    connection: &mut IpcConnection,
    alive: bool,
) -> Result<Option<mxr_protocol::DaemonEvent>, String> {
    if !alive {
        return Err("connection closed".into());
    }
    match connection.next_event().await {
        Ok(message) => match message.payload {
            IpcPayload::Event(event) => Ok(Some(event)),
            other => {
                tracing::warn!(?other, "unexpected idle IPC frame; dropping");
                Ok(None)
            }
        },
        Err(ClientError::Closed) => Err("connection closed".into()),
        Err(error) => Err(Error::from(error).to_string()),
    }
}

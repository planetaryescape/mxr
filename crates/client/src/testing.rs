//! A scripted daemon for testing an app built on [`Mxr`].
//!
//! ```
//! use mxr_client::{ops, testing, Command, Reply};
//!
//! # #[tokio::main(flavor = "current_thread")]
//! # async fn main() {
//! let (mxr, mut daemon) = testing::daemon();
//! let app = tokio::spawn(async move { mxr.call(ops::Count::new("is:unread")).await });
//!
//! let call = daemon.next_call().await.expect("the app asks for a count");
//! assert!(matches!(call.command(), Command::Count(ops::Count { query, .. }) if query == "is:unread"));
//! call.reply(Reply::Count { count: 3 });
//!
//! assert_eq!(app.await.unwrap().unwrap(), 3);
//! # }
//! ```

use crate::attachment_transfer::DownloadedAttachment;
use crate::error::Error;
use crate::ops::Command;
use crate::session::{Answer, Call, Event, Mxr, Shared, Work};
use crate::types::{ArchiveWorkspaceData, IpcErrorKind, Reply};
use std::sync::Arc;
use tokio::sync::mpsc;

/// A session whose calls the test answers.
pub fn daemon() -> (Mxr, FakeDaemon) {
    let (session, calls, shared) = Mxr::scripted();
    (session, FakeDaemon { calls, shared })
}

/// The daemon side of a scripted session.
pub struct FakeDaemon {
    calls: mpsc::UnboundedReceiver<Call>,
    shared: Arc<Shared>,
}

impl FakeDaemon {
    /// The next call, or `None` when every handle to the session is gone.
    pub async fn next_call(&mut self) -> Option<FakeCall> {
        self.calls.recv().await.map(FakeCall)
    }

    /// The next call if the app has already made one.
    pub fn try_next_call(&mut self) -> Option<FakeCall> {
        self.calls.try_recv().ok().map(FakeCall)
    }

    /// Report an event to the app.
    pub fn emit(&self, event: Event) {
        self.shared.emit(event);
    }

    /// Set the workspace the session belongs to.
    pub fn set_workspace(&self, workspace: ArchiveWorkspaceData) {
        self.shared.set_workspace(workspace);
    }
}

/// One call from the app, waiting for an answer. Dropping it ends the call
/// with [`Error::SessionEnded`].
pub struct FakeCall(Call);

impl FakeCall {
    /// What the app asked for.
    ///
    /// # Panics
    ///
    /// Panics on an attachment upload or download.
    pub fn command(&self) -> &Command {
        match &self.0.work {
            Work::Command(command) => command,
            #[expect(clippy::panic, reason = "a wrong expectation must fail the test")]
            _ => panic!("the app transferred an attachment instead of running an operation"),
        }
    }

    /// The workspace the app bound the call to with
    /// [`Mxr::for_workspace`].
    pub fn workspace(&self) -> Option<&ArchiveWorkspaceData> {
        self.0.workspace.as_ref()
    }

    pub fn reply(self, reply: Reply) {
        let _ = self.0.reply.send(Ok(Answer::Reply(Box::new(reply))));
    }

    /// Answer an attachment download.
    pub fn downloaded(self, file: DownloadedAttachment) {
        let _ = self.0.reply.send(Ok(Answer::Downloaded(file)));
    }

    pub fn fail(self, error: Error) {
        let _ = self.0.reply.send(Err(error));
    }

    /// Refuse the call the way the daemon does.
    pub fn refuse(self, message: impl Into<String>, kind: IpcErrorKind) {
        self.fail(Error::Daemon {
            message: message.into(),
            kind,
            code: "refused".into(),
            retryable: false,
            details: None,
        });
    }
}

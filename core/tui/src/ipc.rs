use mxr_core::MxrError;
use mxr_sdk::types::ArchiveWorkspaceData;
use mxr_sdk::{Command, Error, Event, Launch, Mxr, Operation, SelectedDaemonTarget};
use tokio::sync::mpsc;

use crate::async_result::AsyncResult;

tokio::task_local! { pub(crate) static COMMAND_OWNER: Option<ArchiveWorkspaceData>; }

pub(crate) async fn connect(
    target: SelectedDaemonTarget,
    result_tx: mpsc::UnboundedSender<AsyncResult>,
) -> Result<Mxr, Error> {
    Mxr::builder()
        .daemon(target)
        .client(mxr_sdk::types::ClientKind::Tui)
        .launch(Launch::ThisProgram)
        .read_concurrency(4)
        .on_event(move |event| {
            let _ = result_tx.send(match event {
                Event::Connection(state) => AsyncResult::ConnectionState(state),
                Event::Workspace(workspace) => AsyncResult::WorkspaceOwner(workspace),
                Event::Daemon(event) => AsyncResult::DaemonEvent(*event),
                Event::Lagged(_) => return,
            });
        })
        .connect()
        .await
}

/// Run one operation for the workspace that owns the work.
pub(crate) async fn ipc_try<O: Operation>(mxr: &Mxr, operation: O) -> Result<O::Output, Error> {
    let command: Command = operation.into();
    let reply = match command_owner(&command)? {
        Some(owner) => mxr.for_workspace(owner).call(command).await?,
        None => mxr.call(command).await?,
    };
    O::decode(reply)
}

pub(crate) async fn ipc_call<O: Operation>(mxr: &Mxr, operation: O) -> Result<O::Output, MxrError> {
    Ok(ipc_try(mxr, operation).await?)
}

fn command_owner(command: &Command) -> Result<Option<ArchiveWorkspaceData>, Error> {
    let retained =
        crate::send_recovery_state::owner_for_command(command).map_err(|error| Error::Local {
            message: error.to_string(),
        })?;
    let captured = COMMAND_OWNER.try_with(Clone::clone).ok().flatten();
    if retained.is_some() && captured.is_some() && retained != captured {
        return Err(Error::Local {
            message:
                "Queued command belongs to another workspace; retained private work was not applied"
                    .into(),
        });
    }
    Ok(retained.or(captured))
}

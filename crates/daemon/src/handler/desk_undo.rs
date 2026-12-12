use super::HandlerError;
use crate::state::AppState;
use chrono::Utc;
use mxr_store::DeskUndo;

pub(super) async fn restore_desk_state(
    state: &AppState,
    desk: &DeskUndo,
    applied_at: i64,
) -> Result<(), HandlerError> {
    state
        .store
        .put_back_desk_dismissals(&desk.dismissals)
        .await?;
    state.store.put_back_mode_done(&desk.mode_done).await?;
    let reopened = state
        .store
        .reopen_ticked_todo_ids(&desk.todos_ticked, desk.ticked_at, Utc::now())
        .await?;
    let reopened = state.store.get_todos(&reopened).await?;
    super::records::unfile_todos(state, &reopened).await;
    for resolution in &desk.promise_resolutions {
        let restored = state.store.undo_promise_resolution(resolution).await?;
        super::records::unfile_todos(state, &restored).await;
    }
    for commitment in &desk.commitments {
        state
            .store
            .undo_ticked_commitment(commitment, desk.ticked_at, applied_at)
            .await?;
    }
    for (message_id, set_at) in &desk.reply_later {
        super::reply_later::set_reply_later_at(state, message_id, true, *set_at).await?;
    }
    super::deferral::restore_timers(state, desk, applied_at).await
}

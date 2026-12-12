use super::mode_rules::merge_marks;
use super::HandlerError;
use crate::state::AppState;
use mxr_core::id::{AccountId, ThreadId};
use mxr_protocol::ModeKindData;
use mxr_store::DeskDismissal;
use std::collections::HashMap;

pub(crate) const MEMBERSHIP_MAX_THREADS: usize = 100;

pub(super) const fn mark_name(mode: ModeKindData) -> Option<&'static str> {
    match mode {
        ModeKindData::Messages => Some("messages"),
        ModeKindData::Updates => Some("updates"),
        ModeKindData::Reading => Some("reading"),
        ModeKindData::Todo | ModeKindData::Archive => None,
    }
}

pub(super) async fn messages_dismissals(
    state: &AppState,
    account_id: &AccountId,
) -> Result<HashMap<ThreadId, DeskDismissal>, HandlerError> {
    let mark = mark_name(ModeKindData::Messages).unwrap_or("messages");
    Ok(merge_marks(
        state.store.desk_dismissals(account_id).await?,
        state.store.mode_done_marks(account_id, mark).await?,
    ))
}

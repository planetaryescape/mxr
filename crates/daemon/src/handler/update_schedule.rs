use crate::state::AppState;
use mxr_updates::Cuts;
pub(super) fn cuts(state: &AppState) -> Cuts {
    cuts_from(&state.config_snapshot().updates.cuts)
}

pub(crate) fn cuts_from(configured: &[String]) -> Cuts {
    Cuts::parse(configured).unwrap_or_else(|error| {
        tracing::warn!(%error, "updates.cuts is invalid; using 08:00 and 16:30");
        Cuts::default()
    })
}

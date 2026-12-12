use super::places::{sweep_selection, SweepScope};
use super::{mutations, HandlerError, HandlerResult};
use crate::state::AppState;
use mxr_core::id::AccountId;
use mxr_protocol::{MailPlaceData, MutationCommand, ResponseData};
use std::sync::Arc;

pub(super) async fn sweep_place(
    state: &Arc<AppState>,
    place: MailPlaceData,
    account_id: Option<&AccountId>,
    sender_email: Option<&str>,
    dry_run: bool,
    preview_token: Option<&str>,
) -> HandlerResult {
    let scope = SweepScope {
        place,
        account_id: account_id.cloned(),
        sender_email: sender_email.map(|email| email.trim().to_ascii_lowercase()),
    };
    if dry_run {
        let mut selection = sweep_selection(state, &scope, None).await?;
        if !selection.message_ids.is_empty() {
            let ids = selection.message_ids.into_iter().collect();
            selection.preview.preview_token = Some(state.sweep_previews.insert(scope, ids));
        }
        return Ok(ResponseData::PlaceSwept {
            preview: selection.preview,
            dry_run: true,
            job: None,
        });
    }

    let token = preview_token.ok_or_else(|| {
        HandlerError::from(
            "sweep: preview it first (dry_run) and pass its preview_token".to_string(),
        )
    })?;
    let previewed = state.sweep_previews.take(token, &scope)?;
    let selection = sweep_selection(state, &scope, Some(&previewed.message_ids)).await?;
    if selection.message_ids.is_empty() {
        return Ok(ResponseData::PlaceSwept {
            preview: selection.preview,
            dry_run: false,
            job: None,
        });
    }
    let started = mutations::start_mutation_job(
        state.clone(),
        MutationCommand::Archive {
            message_ids: selection.message_ids,
        },
        None,
        mutations::ChunkGuard::Sweep(scope),
    )
    .await?;
    let ResponseData::JobStarted { job } = started else {
        return Err(HandlerError::from(
            "sweep: the archive job did not start".to_string(),
        ));
    };
    Ok(ResponseData::PlaceSwept {
        preview: selection.preview,
        dry_run: false,
        job: Some(job),
    })
}

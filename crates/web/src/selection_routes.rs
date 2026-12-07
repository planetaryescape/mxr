use crate::routes_v6::dispatch;
use crate::{AppState, AuthQuery, BridgeError};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::{routing::post, Json, Router};
use mxr_protocol::{
    JobData, MutationCommand, Request, ResponseData, SelectionData, SelectionPreviewData,
};
use serde::Deserialize;
use utoipa::ToSchema;

#[derive(Deserialize, ToSchema)]
pub(crate) struct PreviewSelectionBody {
    selection: SelectionData,
    mutation: MutationCommand,
    sample_size: Option<u32>,
}

#[derive(Deserialize, ToSchema)]
pub(crate) struct StartSelectionBody {
    job_id: String,
    preview_token: String,
    selection: SelectionData,
    mutation: MutationCommand,
    client_correlation_id: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/mail/selection-jobs/preview",
    summary = "Freeze the matching messages and return counts, a sample and a single-use token",
    request_body = PreviewSelectionBody,
    responses((status = 200, description = "Daemon selection review", body = SelectionPreviewData),
              (status = 401, description = "Missing or invalid bridge token")))]
pub(crate) async fn preview_selection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<PreviewSelectionBody>,
) -> Result<Json<SelectionPreviewData>, BridgeError> {
    let request = Request::PreviewSelection {
        selection: body.selection,
        mutation: body.mutation,
        sample_size: body.sample_size,
    };
    match dispatch(&state, &headers, auth.token.as_deref(), request).await? {
        ResponseData::SelectionPreview { preview } => Ok(Json(preview)),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[utoipa::path(post, path = "/api/v1/mail/selection-jobs",
    summary = "Start the reviewed search mutation with its original selection, action and token",
    request_body = StartSelectionBody,
    responses((status = 200, description = "Daemon job; poll /mail/jobs/{job_id}", body = JobData),
              (status = 401, description = "Missing or invalid bridge token")))]
pub(crate) async fn start_selection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<StartSelectionBody>,
) -> Result<Json<JobData>, BridgeError> {
    let request = Request::StartSelectionJob {
        job_id: body.job_id,
        preview_token: body.preview_token,
        selection: body.selection,
        mutation: body.mutation,
        client_correlation_id: body.client_correlation_id,
    };
    match dispatch(&state, &headers, auth.token.as_deref(), request).await? {
        ResponseData::JobStarted { job } => Ok(Json(job)),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/selection-jobs/preview", post(preview_selection))
        .route("/selection-jobs", post(start_selection))
}

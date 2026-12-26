//! Routes for the `Request` variants that had no HTTP surface in v0.4.x.
//!
//! Handlers proxy the IPC `Request` to the daemon and return the matching
//! `ResponseData` variant as JSON. They're deliberately thin: shaping
//! belongs in clients (per the IPC bucket rules), and the OpenAPI schema
//! published in slice 2 already documents the ResponseData wire format.
//!
//! Long-running operations (`RebuildAnalytics`, `Unsubscribe`, semantic
//! reindex) emit `OperationStarted/Progress/Completed` events on the
//! WebSocket stream — see slice 7 integration tests for the contract.

use crate::{ensure_authorized, ipc_request, AppState, AuthQuery, BridgeError};
use axum::{
    extract::{Path, Query, RawQuery, State},
    http::HeaderMap,
    routing::{delete, get, post},
    Json, Router,
};
use mxr_core::{
    id::{AccountId, DraftId, MessageId, ThreadId},
    types::{
        Address, Draft, ExportFormat, MessageFlags, ResponseTimeDirection, SemanticProfile,
        StaleBallInCourt, StorageGroupBy,
    },
    SearchMode,
};
use mxr_protocol::{
    AccountConfigData, CommitmentStatusData, DraftLengthHintData, DraftRefineKnobsData,
    MutationCommand, Request, ResponseData, ScreenerDispositionData, SignatureContextData,
    VoiceRegisterData,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::str::FromStr;

fn parse_account_id(raw: &str) -> Result<AccountId, BridgeError> {
    AccountId::from_str(raw)
        .map_err(|err| BridgeError::BadRequest(format!("invalid account_id: {err}")))
}

pub(crate) async fn dispatch(
    state: &AppState,
    headers: &HeaderMap,
    token_query: Option<&str>,
    request: Request,
) -> Result<ResponseData, BridgeError> {
    ensure_authorized(headers, token_query, &state.config.auth_token)?;
    ipc_request(&state.config.socket_path, request).await
}

/// Pass through the raw ResponseData JSON for variants where the bridge
/// doesn't add shape on top of what the daemon already produces. The
/// OpenAPI spec from slice 2 already documents the variant layouts.
pub(crate) fn passthrough(response: ResponseData) -> Result<Json<Value>, BridgeError> {
    serde_json::to_value(&response)
        .map(Json)
        .map_err(|err| BridgeError::Ipc(format!("response serialize: {err}")))
}

async fn ping(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(&state, &headers, auth.token.as_deref(), Request::Ping).await?;
    match response {
        ResponseData::Pong => Ok(Json(json!({ "pong": true }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn shutdown(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(&state, &headers, auth.token.as_deref(), Request::Shutdown).await?;
    match response {
        ResponseData::Ack => Ok(Json(json!({ "shutdown": "scheduled" }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, Default)]
struct EventsQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default = "default_log_limit")]
    limit: u32,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    category_prefix: Option<String>,
    #[serde(default)]
    since: Option<i64>,
    #[serde(default)]
    until: Option<i64>,
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    offset: u32,
}

fn default_log_limit() -> u32 {
    200
}

async fn list_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<EventsQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListEvents {
            limit: query.limit,
            level: query.level,
            category: query.category,
            category_prefix: query.category_prefix,
            since: query.since,
            until: query.until,
            search: query.search,
            offset: query.offset,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, Default)]
struct LogsQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default = "default_log_limit")]
    limit: u32,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    search: Option<String>,
}

async fn get_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<LogsQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetLogs {
            limit: query.limit,
            level: query.level,
            search: query.search,
        },
    )
    .await?;
    passthrough(response)
}

async fn list_event_categories(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TokenOnlyQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListEventCategories,
    )
    .await?;
    passthrough(response)
}

async fn count_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<EventsQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::CountEvents {
            level: query.level,
            category: query.category,
            category_prefix: query.category_prefix,
            since: query.since,
            until: query.until,
            search: query.search,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, Default)]
struct WrappedQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
    since_unix: i64,
    until_unix: i64,
    #[serde(default = "default_wrapped_label")]
    label: String,
}

fn default_wrapped_label() -> String {
    "wrapped".into()
}

async fn analytics_wrapped(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<WrappedQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::Wrapped {
            account_id: account,
            since_unix: query.since_unix,
            until_unix: query.until_unix,
            label: query.label,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct StorageBreakdownQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    group_by: Option<String>,
    #[serde(default = "default_breakdown_limit")]
    limit: u32,
}

fn default_breakdown_limit() -> u32 {
    50
}

async fn analytics_storage_breakdown(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<StorageBreakdownQuery>,
) -> Result<Json<Value>, BridgeError> {
    let group_by = match query.group_by.as_deref() {
        Some("sender") | None => StorageGroupBy::Sender,
        Some("mimetype" | "mime") => StorageGroupBy::Mimetype,
        Some("label") => StorageGroupBy::Label,
        Some(other) => {
            return Err(BridgeError::BadRequest(format!("unknown group_by={other}")));
        }
    };
    let account = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListStorageBreakdown {
            account_id: account,
            group_by,
            limit: query.limit,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct LargestMessagesQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    since_days: Option<u32>,
    #[serde(default = "default_breakdown_limit")]
    limit: u32,
}

async fn analytics_largest_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<LargestMessagesQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListLargestMessages {
            account_id: account,
            since_days: query.since_days,
            limit: query.limit,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct StaleThreadsQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default = "default_perspective")]
    perspective: String,
    #[serde(default = "default_older_than")]
    older_than_days: u32,
    #[serde(default = "default_within_days")]
    within_days: u32,
    #[serde(default = "default_breakdown_limit")]
    limit: u32,
}

fn default_perspective() -> String {
    "user".into()
}
fn default_older_than() -> u32 {
    14
}
fn default_within_days() -> u32 {
    180
}

async fn analytics_stale_threads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<StaleThreadsQuery>,
) -> Result<Json<Value>, BridgeError> {
    let perspective = match query.perspective.as_str() {
        "mine" | "user" => StaleBallInCourt::Mine,
        "theirs" | "counterparty" => StaleBallInCourt::Theirs,
        other => {
            return Err(BridgeError::BadRequest(format!(
                "unknown perspective={other}"
            )));
        }
    };
    let account = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListStaleThreads {
            account_id: account,
            perspective,
            older_than_days: query.older_than_days,
            within_days: query.within_days,
            limit: query.limit,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ContactAsymmetryQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default = "default_min_inbound")]
    min_inbound: u32,
    #[serde(default = "default_breakdown_limit")]
    limit: u32,
}

fn default_min_inbound() -> u32 {
    5
}

async fn analytics_contact_asymmetry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ContactAsymmetryQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListContactAsymmetry {
            account_id: account,
            min_inbound: query.min_inbound,
            limit: query.limit,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ContactDecayQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default = "default_threshold_days")]
    threshold_days: u32,
    #[serde(default = "default_max_lookback")]
    max_lookback_days: u32,
    #[serde(default = "default_breakdown_limit")]
    limit: u32,
}

fn default_threshold_days() -> u32 {
    30
}
fn default_max_lookback() -> u32 {
    365
}

async fn analytics_contact_decay(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ContactDecayQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListContactDecay {
            account_id: account,
            threshold_days: query.threshold_days,
            max_lookback_days: query.max_lookback_days,
            limit: query.limit,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ResponseTimeQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    direction: Option<String>,
    #[serde(default)]
    counterparty: Option<String>,
    #[serde(default)]
    since_days: Option<u32>,
}

async fn analytics_response_time(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ResponseTimeQuery>,
) -> Result<Json<Value>, BridgeError> {
    let direction = match query.direction.as_deref() {
        None | Some("they_replied" | "they-replied" | "outgoing") => {
            ResponseTimeDirection::TheyReplied
        }
        Some("i_replied" | "i-replied" | "incoming") => ResponseTimeDirection::IReplied,
        Some(other) => {
            return Err(BridgeError::BadRequest(format!(
                "unknown direction={other}"
            )));
        }
    };
    let account = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListResponseTime {
            account_id: account,
            direction,
            counterparty: query.counterparty,
            since_days: query.since_days,
        },
    )
    .await?;
    passthrough(response)
}

async fn analytics_refresh_contacts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RefreshContacts,
    )
    .await?;
    passthrough(response)
}

async fn analytics_rebuild(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RebuildAnalytics,
    )
    .await?;
    passthrough(response)
}

async fn saved_search_unread_counts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListSavedSearchUnreadCounts,
    )
    .await?;
    passthrough(response)
}

async fn list_saved_searches(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListSavedSearches,
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct RunSavedSearchBody {
    name: String,
    #[serde(default = "default_run_limit")]
    limit: u32,
}

fn default_run_limit() -> u32 {
    50
}

async fn run_saved_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<RunSavedSearchBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RunSavedSearch {
            name: body.name,
            limit: body.limit,
            offset: 0,
            account_id: None,
        },
    )
    .await?;
    passthrough(response)
}

async fn list_accounts_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListAccountsConfig,
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, Default)]
struct RemoveAccountQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    purge_local_data: Option<bool>,
    #[serde(default)]
    dry_run: Option<bool>,
}

async fn remove_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Query(query): Query<RemoveAccountQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::RemoveAccountConfig {
            key,
            purge_local_data: query.purge_local_data.unwrap_or(false),
            dry_run: query.dry_run.unwrap_or(false),
        },
    )
    .await?;
    passthrough(response)
}

async fn disable_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::DisableAccountConfig { key },
    )
    .await?;
    passthrough(response)
}

/// Body of `POST /api/v1/platform/accounts/{key}/identity`. Omitted fields keep their stored value.
#[derive(Debug, Deserialize, Default, utoipa::ToSchema)]
pub(crate) struct SetAccountIdentityBody {
    /// One of the eight colour slots; the daemon refuses any other value.
    #[serde(default, deserialize_with = "known_colour")]
    color: Option<mxr_core::AccountColor>,
    /// One to three uppercase letters or digits; the daemon refuses a tag another account holds.
    #[serde(default)]
    tag: Option<String>,
    /// Ask the daemon what would change without saving it.
    #[serde(default)]
    dry_run: bool,
}

/// A slot this build doesn't know decodes as `Unknown` so an accounts list
/// from a newer daemon still parses. A request body may not name one: the
/// bridge refuses it here, before any IPC.
fn known_colour<'de, D>(deserializer: D) -> Result<Option<mxr_core::AccountColor>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match <Option<mxr_core::AccountColor> as serde::Deserialize>::deserialize(deserializer)? {
        Some(mxr_core::AccountColor::Unknown) => Err(serde::de::Error::custom(
            "unknown account colour; use one of sky, amber, green, yellow, blue, vermilion, purple, slate",
        )),
        color => Ok(color),
    }
}

async fn set_account_identity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetAccountIdentityBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetAccountIdentity {
            key,
            color: body.color,
            tag: body.tag,
            dry_run: body.dry_run,
        },
    )
    .await?;
    passthrough(response)
}

async fn list_account_addresses(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = parse_account_id(&account_id)?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListAccountAddresses { account_id: id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct AddAddressBody {
    email: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    dry_run: bool,
}

async fn add_account_address(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<AddAddressBody>,
) -> Result<Json<Value>, BridgeError> {
    let id = parse_account_id(&account_id)?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::AddAccountAddress {
            account_id: id,
            email: body.email,
            primary: body.primary,
            dry_run: body.dry_run,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct EmailBody {
    email: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct RemoveAddressBody {
    email: String,
    #[serde(default)]
    dry_run: bool,
}

async fn remove_account_address(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<RemoveAddressBody>,
) -> Result<Json<Value>, BridgeError> {
    let id = parse_account_id(&account_id)?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RemoveAccountAddress {
            account_id: id,
            email: body.email,
            dry_run: body.dry_run,
        },
    )
    .await?;
    passthrough(response)
}

async fn set_primary_account_address(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(account_id): Path<String>,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<EmailBody>,
) -> Result<Json<Value>, BridgeError> {
    let id = parse_account_id(&account_id)?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetPrimaryAccountAddress {
            account_id: id,
            email: body.email,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct EnableSemanticBody {
    enabled: bool,
}

async fn semantic_enable(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<EnableSemanticBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::EnableSemantic {
            enabled: body.enabled,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ProfileBody {
    /// `SemanticProfile` is a serde-tagged enum; clients send the same
    /// JSON shape they would over IPC (e.g. `{"profile":"bge-small-en-v1.5"}`).
    profile: SemanticProfile,
}

async fn semantic_install_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<ProfileBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::InstallSemanticProfile {
            profile: body.profile,
        },
    )
    .await?;
    passthrough(response)
}

async fn semantic_use_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<ProfileBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::UseSemanticProfile {
            profile: body.profile,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct UndoMutationBody {
    mutation_id: String,
}

async fn undo_mutation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<UndoMutationBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::UndoMutation {
            mutation_id: body.mutation_id,
        },
    )
    .await?;
    passthrough(response)
}

/// Body for `POST /mail/mutation-jobs`: a `MutationCommand` in its wire
/// shape (`{"mutation": "Archive", "message_ids": [...]}`) plus an optional
/// correlation id echoed into daemon logs.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct StartMutationJobBody {
    #[serde(flatten)]
    mutation: MutationCommand,
    #[serde(default)]
    client_correlation_id: Option<String>,
}

/// Starts the mutation as a daemon background job and returns at once. The
/// top-level `job_id` duplicates `job.job_id` so a client can poll
/// `/mail/jobs/{job_id}` without digging into the job payload.
async fn start_mutation_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<StartMutationJobBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::StartMutationJob {
            mutation: body.mutation,
            client_correlation_id: body.client_correlation_id,
        },
    )
    .await?;
    let job_id = match &response {
        ResponseData::JobStarted { job } => job.job_id.clone(),
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    let Json(mut value) = passthrough(response)?;
    value["job_id"] = Value::String(job_id);
    Ok(Json(value))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ArchivePreviewBody {
    pub identity: mxr_protocol::ArchiveIdentityData,
    pub mutation: MutationCommand,
}
#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ArchiveSubmitBody {
    pub identity: mxr_protocol::ArchiveIdentityData,
    pub review_id: String,
    pub mutation: MutationCommand,
}
#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ArchiveQueryBody {
    pub identity: mxr_protocol::ArchiveIdentityData,
}
async fn archive_workspace(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    passthrough(
        dispatch(
            &state,
            &headers,
            auth.token.as_deref(),
            Request::GetArchiveWorkspace,
        )
        .await?,
    )
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct RecoveryActivateBody {
    pub expected_workspace: mxr_protocol::ArchiveWorkspaceData,
    pub source_owner_stopped: bool,
    pub confirm: bool,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct RecoveryPrepareBody {
    pub expected_workspace: mxr_protocol::ArchiveWorkspaceData,
    pub draft_id: String,
    pub expected_revision: i64,
    pub confirm: bool,
}

async fn recovery_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    passthrough(
        dispatch(
            &state,
            &headers,
            auth.token.as_deref(),
            Request::GetRecoveryStatus,
        )
        .await?,
    )
}

async fn recovery_activate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    body: Result<Json<RecoveryActivateBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let Json(body) = body.map_err(|rejection| BridgeError::BadRequest(rejection.body_text()))?;
    if body.confirm && !body.source_owner_stopped {
        return Err(BridgeError::BadRequest(
            "Confirm activation only after stopping the prior owner and setting source_owner_stopped=true".into(),
        ));
    }
    if crate::workspace_owner::captured().as_ref() != Some(&body.expected_workspace) {
        return Err(BridgeError::ArchiveConflict {
            message: "Recovery action belongs to another workspace generation".into(),
            kind: mxr_protocol::IpcErrorKind::InvalidRequest,
            code: "workspace_conflict".into(),
            details: None,
        });
    }
    passthrough(
        dispatch(
            &state,
            &headers,
            auth.token.as_deref(),
            Request::ActivateRecovery {
                expected_workspace: body.expected_workspace,
                source_owner_stopped: body.source_owner_stopped,
                dry_run: !body.confirm,
            },
        )
        .await?,
    )
}

async fn recovery_prepare(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    body: Result<Json<RecoveryPrepareBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let Json(body) = body.map_err(|rejection| BridgeError::BadRequest(rejection.body_text()))?;
    if crate::workspace_owner::captured().as_ref() != Some(&body.expected_workspace) {
        return Err(BridgeError::ArchiveConflict {
            message: "Recovery action belongs to another workspace generation".into(),
            kind: mxr_protocol::IpcErrorKind::InvalidRequest,
            code: "workspace_conflict".into(),
            details: None,
        });
    }
    let draft_id = DraftId::from_str(&body.draft_id)
        .map_err(|error| BridgeError::BadRequest(format!("invalid draft_id: {error}")))?;
    passthrough(
        dispatch(
            &state,
            &headers,
            auth.token.as_deref(),
            Request::PrepareRecoveredDraft {
                draft_id,
                expected_revision: body.expected_revision,
                expected_workspace: body.expected_workspace,
                dry_run: !body.confirm,
            },
        )
        .await?,
    )
}
async fn archive_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    body: Result<Json<ArchivePreviewBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let Json(body) = body.map_err(|rejection| {
        BridgeError::BadRequest(format!(
            "Invalid Archive request: {}",
            rejection.body_text()
        ))
    })?;
    passthrough(
        dispatch(
            &state,
            &headers,
            auth.token.as_deref(),
            Request::PreviewArchive {
                identity: body.identity,
                mutation: body.mutation,
            },
        )
        .await?,
    )
}
async fn archive_submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    body: Result<Json<ArchiveSubmitBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let Json(body) = body.map_err(|rejection| {
        BridgeError::BadRequest(format!(
            "Invalid Archive request: {}",
            rejection.body_text()
        ))
    })?;
    passthrough(
        dispatch(
            &state,
            &headers,
            auth.token.as_deref(),
            Request::SubmitArchive {
                identity: body.identity,
                review_id: body.review_id,
                mutation: body.mutation,
            },
        )
        .await?,
    )
}
async fn archive_query(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    body: Result<Json<ArchiveQueryBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let Json(body) = body.map_err(|rejection| {
        BridgeError::BadRequest(format!(
            "Invalid Archive request: {}",
            rejection.body_text()
        ))
    })?;
    passthrough(
        dispatch(
            &state,
            &headers,
            auth.token.as_deref(),
            Request::GetArchiveOperation {
                identity: body.identity,
            },
        )
        .await?,
    )
}

async fn list_jobs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(&state, &headers, auth.token.as_deref(), Request::ListJobs).await?;
    passthrough(response)
}

async fn get_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Path(job_id): Path<String>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::GetJob { job_id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct CountQuery {
    #[serde(default)]
    token: Option<String>,
    query: String,
    #[serde(default)]
    mode: Option<String>,
}

async fn count_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CountQuery>,
) -> Result<Json<Value>, BridgeError> {
    let mode = match query.mode.as_deref() {
        None => None,
        Some("lexical") => Some(SearchMode::Lexical),
        Some("hybrid") => Some(SearchMode::Hybrid),
        Some("semantic") => Some(SearchMode::Semantic),
        Some(other) => {
            return Err(BridgeError::BadRequest(format!("unknown mode={other}")));
        }
    };
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::Count {
            query: query.query,
            account_id: None,
            mode,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct SyncStatusQuery {
    #[serde(default)]
    token: Option<String>,
    /// Required — Request::GetSyncStatus takes a non-Optional account_id.
    account_id: String,
}

async fn sync_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SyncStatusQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetSyncStatus { account_id: id },
    )
    .await?;
    passthrough(response)
}

async fn unsnooze(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::Unsnooze { message_id: id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct SetReplyLaterBody {
    flag: bool,
}

async fn set_reply_later(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetReplyLaterBody>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetReplyLater {
            message_id: id,
            flag: body.flag,
        },
    )
    .await?;
    passthrough(response)
}

async fn list_reply_queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListReplyQueue,
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct SetAutoReminderBody {
    sent_message_id: String,
    remind_at: chrono::DateTime<chrono::Utc>,
}

async fn set_auto_reminder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetAutoReminderBody>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&body.sent_message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid sent_message_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetAutoReminder {
            sent_message_id: id,
            remind_at: body.remind_at,
        },
    )
    .await?;
    passthrough(response)
}

async fn cancel_auto_reminder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::CancelAutoReminder {
            sent_message_id: id,
        },
    )
    .await?;
    passthrough(response)
}

async fn schedule_send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<super::request_types::ScheduleStoredDraftRequest>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&body.draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ScheduleSend {
            managed_attachments_reviewed: body.managed_attachments_reviewed,
            expected_revision: body.expected_revision,
            draft_id: id,
            send_at: body.send_at,
            undo_window: body.undo_window,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ScheduledSendsQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default, alias = "account_id")]
    account: Option<String>,
}

/// Drafts waiting to be sent later, soonest first. `?account=` scopes the
/// list to one account; without it every account's scheduled sends are
/// listed, like the drafts list.
async fn list_scheduled_sends(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ScheduledSendsQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = query.account.as_deref().map(parse_account_id).transpose()?;
    match dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListScheduledSends { account_id },
    )
    .await?
    {
        ResponseData::ScheduledSends { sends } => Ok(Json(json!({ "sends": sends }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize)]
struct CancelScheduledSendQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    undo_window: bool,
}

async fn cancel_scheduled_send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(draft_id): Path<String>,
    Query(query): Query<CancelScheduledSendQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::CancelScheduledSend {
            draft_id: id,
            undo_window: query.undo_window,
        },
    )
    .await?;
    passthrough(response)
}

async fn list_snippets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListSnippets,
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct SetSnippetBody {
    name: String,
    body: String,
    #[serde(default)]
    vars: Vec<String>,
}

async fn set_snippet(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetSnippetBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetSnippet {
            name: body.name,
            body: body.body,
            vars: body.vars,
        },
    )
    .await?;
    passthrough(response)
}

async fn delete_snippet(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::DeleteSnippet { name },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct SenderProfileQuery {
    #[serde(default)]
    token: Option<String>,
    account_id: String,
    email: String,
}

async fn get_sender_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SenderProfileQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetSenderProfile {
            account_id,
            email: query.email,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ContactsAutocompleteQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default = "default_autocomplete_limit")]
    limit: u32,
}

fn default_autocomplete_limit() -> u32 {
    10
}

/// One prefix-search hit. `name` is the sender's display name when the daemon
/// has a non-blank one; clients fall back to the address when it is `null`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub(crate) struct ContactSuggestion {
    pub name: Option<String>,
    pub email: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub(crate) struct ContactsAutocompleteResponse {
    pub contacts: Vec<ContactSuggestion>,
}

/// A whole word first, then the start of a word, then any other match: "sam"
/// is Sam before it is Samir.
fn match_rank(contact: &ContactSuggestion, q: &str) -> u8 {
    let mailbox = contact.email.split('@').next().unwrap_or_default();
    let known_as = format!("{} {mailbox}", contact.name.as_deref().unwrap_or_default());
    known_as
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .map(|word| match word {
            word if word == q => 0,
            word if word.starts_with(q) => 1,
            _ => 2,
        })
        .min()
        .unwrap_or(2)
}

/// Filtered prefix-search over the user's known senders. Returns up to `limit`
/// candidates whose email or display name contain the query (case-insensitive),
/// closest match first and the busiest sender first among equals.
async fn contacts_autocomplete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ContactsAutocompleteQuery>,
) -> Result<Json<ContactsAutocompleteResponse>, BridgeError> {
    let scan_limit = query.limit.saturating_mul(20).clamp(50, 500);
    let senders = match dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListSenders {
            account_id: None,
            limit: scan_limit,
            since_unix: None,
        },
    )
    .await?
    {
        ResponseData::Senders { senders } => senders,
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    let q = query.q.unwrap_or_default().to_lowercase();
    let limit = query.limit as usize;
    let mut contacts: Vec<ContactSuggestion> = Vec::new();
    let mut index_by_email: HashMap<String, usize> = HashMap::new();
    for sender in senders {
        let name = sender.display_name.filter(|name| !name.trim().is_empty());
        let name_matches = name
            .as_deref()
            .is_some_and(|name| name.to_lowercase().contains(&q));
        if !q.is_empty() && !sender.sender_email.to_lowercase().contains(&q) && !name_matches {
            continue;
        }
        let key = sender.sender_email.to_lowercase();
        if let Some(&index) = index_by_email.get(&key) {
            let existing = &mut contacts[index];
            if existing.name.is_none() {
                existing.name = name;
            }
            continue;
        }
        index_by_email.insert(key, contacts.len());
        contacts.push(ContactSuggestion {
            name,
            email: sender.sender_email,
        });
    }
    contacts.sort_by_key(|contact| match_rank(contact, &q));
    contacts.truncate(limit);
    Ok(Json(ContactsAutocompleteResponse { contacts }))
}

#[derive(Debug, Deserialize)]
struct RelationshipProfileQuery {
    #[serde(default)]
    token: Option<String>,
    account_id: String,
    email: String,
}

async fn get_relationship_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RelationshipProfileQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetRelationshipProfile {
            account_id,
            email: query.email,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct RebuildRelationshipBody {
    account_id: String,
    email: String,
}

async fn rebuild_relationship_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<RebuildRelationshipBody>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&body.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RebuildRelationshipProfile {
            account_id,
            email: body.email,
        },
    )
    .await?;
    passthrough(response)
}

async fn rebuild_relationship_profiles(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<crate::request_types::RebuildRelationshipsRequest>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RebuildRelationshipProfiles {
            account_id,
            since_days: body.since_days.unwrap_or(30),
            dry_run: body.dry_run,
        },
    )
    .await?;
    match response {
        ResponseData::RelationshipRebuild { summary } => Ok(Json(json!({ "summary": summary }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize)]
struct CommitmentsQuery {
    #[serde(default)]
    token: Option<String>,
    account_id: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    status: Option<CommitmentStatusData>,
}

async fn list_commitments(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CommitmentsQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListCommitments {
            account_id,
            email: query.email,
            status: query.status,
        },
    )
    .await?;
    passthrough(response)
}

async fn resolve_commitment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(commitment_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ResolveCommitment { commitment_id },
    )
    .await?;
    passthrough(response)
}

async fn reopen_commitment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(commitment_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ReopenCommitment { commitment_id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ThreadBriefingQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    refresh: bool,
}

/// Render a thread briefing for someone returning to a dormant thread.
/// Cached unless `refresh=true`.
async fn get_thread_briefing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(thread_id): Path<String>,
    Query(query): Query<ThreadBriefingQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = ThreadId::from_str(&thread_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid thread_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetThreadBriefing {
            thread_id: id,
            refresh: query.refresh,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct RecipientBriefingQuery {
    #[serde(default)]
    token: Option<String>,
    account_id: String,
    email: String,
    #[serde(default)]
    refresh: bool,
}

/// Render a recipient briefing for compose-time context.
async fn get_recipient_briefing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RecipientBriefingQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetRecipientBriefing {
            account_id,
            email: query.email,
            refresh: query.refresh,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct FindExpertQuery {
    #[serde(default)]
    token: Option<String>,
    account_id: String,
    query: String,
    #[serde(default)]
    include_self: bool,
    #[serde(default = "default_expert_limit")]
    limit: u32,
}

fn default_expert_limit() -> u32 {
    5
}

/// Find people in the local archive who have answered similar questions.
async fn find_expert(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FindExpertQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::FindExpert {
            account_id,
            query: query.query,
            include_self: query.include_self,
            limit: query.limit,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ScreenerQueueQuery {
    #[serde(default)]
    token: Option<String>,
    account_id: String,
    #[serde(default = "default_screener_limit")]
    limit: u32,
    /// Every sender without a decision, not just the set the Screener
    /// count counts.
    #[serde(default)]
    all_senders: bool,
}

fn default_screener_limit() -> u32 {
    100
}

async fn list_screener_queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ScreenerQueueQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListScreenerQueue {
            account_id,
            limit: query.limit,
            all_senders: query.all_senders,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct AccountQuery {
    #[serde(default)]
    token: Option<String>,
    account_id: String,
}

async fn list_screener_decisions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AccountQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListScreenerDecisions { account_id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct SetScreenerDecisionBody {
    account_id: String,
    sender_email: String,
    disposition: ScreenerDispositionData,
    #[serde(default)]
    route_label: Option<String>,
}

async fn set_screener_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetScreenerDecisionBody>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&body.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetScreenerDecision {
            account_id,
            sender_email: body.sender_email,
            disposition: body.disposition,
            route_label: body.route_label,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ClearScreenerDecisionBody {
    account_id: String,
    sender_email: String,
}

async fn clear_screener_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<ClearScreenerDecisionBody>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&body.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ClearScreenerDecision {
            account_id,
            sender_email: body.sender_email,
        },
    )
    .await?;
    passthrough(response)
}

async fn summarize_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(thread_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = ThreadId::from_str(&thread_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid thread_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SummarizeThread { thread_id: id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct DraftComposeBody {
    /// Required for a new message; derived from the thread otherwise.
    #[serde(default)]
    account_id: Option<String>,
    /// Recipient for a brand-new message (omit for thread replies).
    #[serde(default)]
    to: Option<Address>,
    /// The user's purpose/instruction.
    instruction: String,
    /// Reply to the thread containing this message (compose reply/forward).
    #[serde(default)]
    source_message_id: Option<String>,
    /// Reply to this thread directly (reader / quick-reply).
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default)]
    register: Option<VoiceRegisterData>,
    #[serde(default)]
    length_hint: Option<DraftLengthHintData>,
}

async fn draft_compose(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<DraftComposeBody>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let source_message_id = body
        .source_message_id
        .as_deref()
        .map(MessageId::from_str)
        .transpose()
        .map_err(|err| BridgeError::BadRequest(format!("invalid source_message_id: {err}")))?;
    let thread_id = body
        .thread_id
        .as_deref()
        .map(ThreadId::from_str)
        .transpose()
        .map_err(|err| BridgeError::BadRequest(format!("invalid thread_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::DraftCompose {
            account_id,
            to: body.to,
            instruction: body.instruction,
            source_message_id,
            thread_id,
            register: body.register,
            length_hint: body.length_hint,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct DraftRefineBody {
    draft_id: String,
    knobs: DraftRefineKnobsData,
    /// The editor's current text, when it is ahead of the saved draft.
    #[serde(default)]
    body: Option<String>,
}

async fn draft_refine(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<DraftRefineBody>,
) -> Result<Json<Value>, BridgeError> {
    let draft_id = DraftId::from_str(&body.draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::DraftRefine {
            draft_id,
            knobs: body.knobs,
            body: body.body,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct HumanizerTextBody {
    text: String,
    #[serde(default)]
    max_iterations: Option<u8>,
}

async fn humanizer_score(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<HumanizerTextBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::HumanizerScore { text: body.text },
    )
    .await?;
    passthrough(response)
}

async fn humanizer_rewrite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<HumanizerTextBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::HumanizerRewrite {
            text: body.text,
            max_iterations: body.max_iterations,
        },
    )
    .await?;
    passthrough(response)
}

async fn get_user_voice(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AccountQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetUserVoice { account_id },
    )
    .await?;
    passthrough(response)
}

async fn rebuild_user_voice(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AccountQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = parse_account_id(&query.account_id)?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::RebuildUserVoice { account_id },
    )
    .await?;
    passthrough(response)
}

async fn semantic_backfill(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::BackfillSemantic,
    )
    .await?;
    passthrough(response)
}

async fn get_message_body(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::GetBody { message_id: id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, Default)]
struct HtmlImagesQuery {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    allow_remote: bool,
}

async fn get_html_image_assets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(query): Query<HtmlImagesQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetHtmlImageAssets {
            message_id: id,
            allow_remote: query.allow_remote,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct InlineImageQuery {
    #[serde(default)]
    token: Option<String>,
    /// The image's `src` exactly as the HTML body has it, e.g. `cid:logo@x`.
    source: String,
}

/// Largest inline image the bridge will serve. Mail inline images are
/// logos and screenshots; anything larger is an attachment in disguise.
const MAX_INLINE_IMAGE_BYTES: u64 = 15 * 1024 * 1024;

/// Bytes of one inline (`cid:`) image, so the browser can render HTML mail
/// that embeds its pictures. The daemon materializes the part into its
/// attachment cache and reports the path; the bridge runs on the same host
/// and only ever reads a path the daemon returned for this message.
async fn get_inline_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(query): Query<InlineImageQuery>,
) -> Result<axum::response::Response, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    if crate::remote_browser::proof().is_some() {
        return crate::inline_images::read(&state, &headers, id, query.source).await;
    }
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetHtmlImageAssets {
            message_id: id,
            allow_remote: false,
        },
    )
    .await?;
    let ResponseData::HtmlImageAssets { assets, .. } = response else {
        return Err(BridgeError::UnexpectedResponse);
    };
    let asset = assets
        .into_iter()
        .find(|asset| {
            asset.source == query.source
                && asset.status == mxr_core::types::HtmlImageAssetStatus::Ready
                && !matches!(asset.kind, mxr_core::types::HtmlImageSourceKind::Remote)
        })
        .ok_or_else(|| BridgeError::Daemon {
            message: format!("no inline image {} in this message", query.source),
            kind: mxr_protocol::IpcErrorKind::NotFound,
        })?;
    let path = asset.path.ok_or(BridgeError::UnexpectedResponse)?;
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|err| BridgeError::Ipc(format!("inline image unreadable: {err}")))?;
    if metadata.len() > MAX_INLINE_IMAGE_BYTES {
        return Err(BridgeError::BadRequest(
            "inline image too large to preview".into(),
        ));
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|err| BridgeError::Ipc(format!("inline image unreadable: {err}")))?;
    Ok(crate::inline_images::response(
        &headers,
        asset.mime_type.as_deref(),
        bytes,
    ))
}

async fn get_message_headers_ipc(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::GetHeaders { message_id: id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct SetFlagsBody {
    flags: u32,
}

async fn set_message_flags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(message_id): Path<String>,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetFlagsBody>,
) -> Result<Json<Value>, BridgeError> {
    let id = MessageId::from_str(&message_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid message_id: {err}")))?;
    let flags = MessageFlags::from_bits(body.flags).ok_or_else(|| {
        BridgeError::BadRequest(format!(
            "invalid MessageFlags bits 0x{:x} (unknown bits set)",
            body.flags
        ))
    })?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetFlags {
            message_id: id,
            flags,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ExportSearchBody {
    query: String,
    format: ExportFormat,
}

async fn export_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<ExportSearchBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ExportSearch {
            query: body.query,
            account_id: None,
            format: body.format,
        },
    )
    .await?;
    passthrough(response)
}

async fn list_orphaned_drafts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListOrphanedDrafts,
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct DraftSyncListQuery {
    token: Option<String>,
    #[serde(alias = "account_id")]
    account: Option<String>,
}

async fn list_draft_sync_statuses(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<DraftSyncListQuery>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = query.account.as_deref().map(parse_account_id).transpose()?;
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::ListDraftSyncStatuses { account_id },
    )
    .await?;
    passthrough(response)
}

async fn get_draft_sync_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(draft_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::GetDraftSyncStatus { draft_id: id },
    )
    .await?;
    passthrough(response)
}

async fn retry_draft_sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(draft_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RetryDraftSync { draft_id: id },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ResolveDraftConflictBody {
    pub resolution: mxr_core::DraftConflictResolution,
    #[serde(default)]
    pub expected_revision: Option<i64>,
}

async fn resolve_draft_conflict(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(draft_id): Path<String>,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<ResolveDraftConflictBody>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ResolveDraftConflict {
            draft_id: id,
            resolution: body.resolution,
            expected_revision: body.expected_revision,
        },
    )
    .await?;
    passthrough(response)
}

async fn reset_orphaned_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(draft_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ResetOrphanedDraft { draft_id: id },
    )
    .await?;
    passthrough(response)
}

#[derive(Deserialize)]
struct ReviewedSendQuery {
    #[serde(default)]
    managed_attachments_reviewed: bool,
    token: Option<String>,
    operation_id: String,
    expected_revision: i64,
}
#[derive(Deserialize)]
struct OutcomeQuery {
    token: Option<String>,
    account_id: String,
}
async fn get_send_outcome(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(operation_id): Path<String>,
    Query(query): Query<OutcomeQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        query.token.as_deref(),
        Request::GetSendOutcome {
            account_id: parse_account_id(&query.account_id)?,
            operation_id,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct RecoverSendBody {
    pub dry_run: bool,
    pub expected_evidence_sha256: Option<String>,
}

async fn recover_send_outcome(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(operation_id): Path<String>,
    Query(query): Query<OutcomeQuery>,
    Json(body): Json<RecoverSendBody>,
) -> Result<Json<Value>, BridgeError> {
    passthrough(
        dispatch(
            &state,
            &headers,
            query.token.as_deref(),
            Request::RecoverSendOutcome {
                account_id: parse_account_id(&query.account_id)?,
                operation_id,
                dry_run: body.dry_run,
                expected_evidence_sha256: body.expected_evidence_sha256,
            },
        )
        .await?,
    )
}

async fn send_stored_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(draft_id): Path<String>,
    Query(auth): Query<ReviewedSendQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SendStoredDraft {
            managed_attachments_reviewed: auth.managed_attachments_reviewed,
            send_identity: Some(mxr_core::SendIdentity {
                operation_id: auth.operation_id.clone(),
                expected_revision: auth.expected_revision,
            }),
            draft_id: id.clone(),
            override_safety_token: None,
        },
    )
    .await?;
    let message_id = match &response {
        ResponseData::SendReceipt {
            local_message_id, ..
        } => Some(local_message_id.clone()),
        _ => None,
    };
    let Json(mut body) = passthrough(response)?;
    if let Some(object) = body.as_object_mut() {
        object.insert("draft_id".into(), json!(id));
        object.insert("message_id".into(), json!(message_id));
    }
    Ok(Json(body))
}

/// Upsert-by-id: editing an existing stored draft (loaded via `GetDraft`)
/// must save in place rather than mint a duplicate row, so this tries
/// `UpdateDraft` first and falls back to `SaveDraft` (insert) only when the
/// daemon reports the id doesn't exist yet — i.e. a genuinely new draft.
async fn save_draft_local(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(draft): Json<Draft>,
) -> Result<Json<Value>, BridgeError> {
    match dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::UpdateDraft {
            draft: draft.clone(),
        },
    )
    .await
    {
        Ok(response) => passthrough(response),
        Err(BridgeError::Daemon { kind, message })
            if kind == mxr_protocol::IpcErrorKind::NotFound
                || message.to_lowercase().contains("not found") =>
        {
            let response = dispatch(
                &state,
                &headers,
                auth.token.as_deref(),
                Request::SaveDraft { draft },
            )
            .await?;
            passthrough(response)
        }
        Err(err) => Err(err),
    }
}

async fn delete_draft_stored(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(draft_id): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let id = DraftId::from_str(&draft_id)
        .map_err(|err| BridgeError::BadRequest(format!("invalid draft_id: {err}")))?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::DeleteDraft {
            expected_revision: auth.expected_revision,
            draft_id: id,
        },
    )
    .await?;
    passthrough(response)
}

async fn list_signatures(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListSignatures,
    )
    .await?;
    passthrough(response)
}

async fn list_signature_defaults(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ListSignatureDefaults,
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct SetSignatureBody {
    name: String,
    body: String,
}

async fn set_signature(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetSignatureBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetSignature {
            name: body.name,
            body: body.body,
        },
    )
    .await?;
    passthrough(response)
}

async fn delete_signature(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::DeleteSignature { name },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct SetSignatureDefaultBody {
    name: String,
    kind: SignatureContextData,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    from_email: Option<String>,
}

async fn set_signature_default(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<SetSignatureDefaultBody>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::SetSignatureDefault {
            name: body.name,
            kind: body.kind,
            account_id,
            from_email: body.from_email,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ClearSignatureDefaultBody {
    kind: SignatureContextData,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    from_email: Option<String>,
}

async fn clear_signature_default(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<ClearSignatureDefaultBody>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ClearSignatureDefault {
            kind: body.kind,
            account_id,
            from_email: body.from_email,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ResolveSignatureBody {
    #[serde(default)]
    name: Option<String>,
    kind: SignatureContextData,
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    from_email: Option<String>,
}

async fn resolve_signature(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<ResolveSignatureBody>,
) -> Result<Json<Value>, BridgeError> {
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::ResolveSignature {
            name: body.name,
            kind: body.kind,
            account_id,
            from_email: body.from_email,
        },
    )
    .await?;
    passthrough(response)
}

async fn repair_account_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(account): Json<AccountConfigData>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::RepairAccountConfig { account },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct AuthorizeAccountBody {
    account: AccountConfigData,
    #[serde(default)]
    reauthorize: bool,
}

async fn authorize_account_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<AuthorizeAccountBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        auth.token.as_deref(),
        Request::AuthorizeAccountConfig {
            account: body.account,
            reauthorize: body.reauthorize,
        },
    )
    .await?;
    passthrough(response)
}

/// The list and count routes' filters, parsed from the raw query string by one
/// parser so the two routes can never apply different filters.
///
/// Axum's default `Query` (serde_urlencoded) can't represent this shape: the
/// repeated keys a form sends (`source=cli&source=web`) are a 400 and the
/// bracket keys an array-building client sends (`source[0]=cli`) are silently
/// dropped as unknown fields, so the page showed unfiltered rows. Accept every
/// form a caller sends — repeated, comma-separated, and the legacy bracket
/// index — and never drop a filter the caller asked for.
#[derive(Debug, Default)]
struct ActivityListQuery {
    token: Option<String>,
    since: Option<i64>,
    until: Option<i64>,
    account: Option<String>,
    source: Vec<String>,
    action: Vec<String>,
    prefix: Option<String>,
    target_kind: Option<String>,
    target_id: Option<String>,
    tier: Vec<String>,
    query: Option<String>,
    include_redacted: bool,
    limit: u32,
    cursor: Option<String>,
}

impl ActivityListQuery {
    fn parse(raw: Option<&str>) -> Result<Self, BridgeError> {
        let mut q = Self {
            limit: default_activity_limit(),
            ..Self::default()
        };
        for (key, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
            let (key, value) = (key.as_ref(), value.as_ref());
            match key {
                "token" => q.token = Some(value.to_owned()),
                "since" => q.since = Some(query_number("since", value)?),
                "until" => q.until = Some(query_number("until", value)?),
                "account" => q.account = Some(value.to_owned()),
                "source" => extend_filter(&mut q.source, value),
                "action" => extend_filter(&mut q.action, value),
                "prefix" => q.prefix = Some(value.to_owned()),
                "target_kind" => q.target_kind = Some(value.to_owned()),
                "target_id" => q.target_id = Some(value.to_owned()),
                "tier" => extend_filter(&mut q.tier, value),
                "query" => q.query = Some(value.to_owned()),
                "include_redacted" => q.include_redacted = query_bool("include_redacted", value)?,
                "limit" => q.limit = query_number("limit", value)?,
                "cursor" => q.cursor = Some(value.to_owned()),
                _ if is_indexed_key(key, "source") => extend_filter(&mut q.source, value),
                _ if is_indexed_key(key, "action") => extend_filter(&mut q.action, value),
                _ if is_indexed_key(key, "tier") => extend_filter(&mut q.tier, value),
                _ => {}
            }
        }
        Ok(q)
    }
}

fn default_activity_limit() -> u32 {
    50
}

/// One scalar query parameter. A wrong type is the caller's mistake, not a
/// reason to quietly run with the default.
fn query_number<T>(name: &str, raw: &str) -> Result<T, BridgeError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    raw.parse::<T>()
        .map_err(|err| BridgeError::BadRequest(format!("invalid {name}: {err}")))
}

fn query_bool(name: &str, raw: &str) -> Result<bool, BridgeError> {
    match raw {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(BridgeError::BadRequest(format!(
            "invalid {name}: expected true or false"
        ))),
    }
}

/// Append one query value to a list filter. Repeated keys and comma-separated
/// values both land here; blank segments are skipped.
fn extend_filter(values: &mut Vec<String>, raw: &str) {
    for value in raw.split(',') {
        let value = value.trim();
        if !value.is_empty() {
            values.push(value.to_owned());
        }
    }
}

/// `source[0]`, `source[]`: the array style URLSearchParams builders and older
/// web clients sent. serde_urlencoded treated these as unknown fields.
fn is_indexed_key(key: &str, field: &str) -> bool {
    key.strip_prefix(field)
        .and_then(|rest| rest.strip_prefix('['))
        .and_then(|rest| rest.strip_suffix(']'))
        .is_some_and(|index| index.is_empty() || index.parse::<usize>().is_ok())
}

/// The client kind `s` names, or the caller's mistake: dropping a source the
/// user picked would show every row instead of theirs.
fn parse_source(s: &str) -> Result<mxr_protocol::ClientKind, BridgeError> {
    s.parse::<mxr_protocol::ClientKind>()
        .map_err(|err| BridgeError::BadRequest(err.to_string()))
}

fn parse_tier(s: &str) -> Option<mxr_protocol::ActivityTier> {
    match s {
        "ephemeral" => Some(mxr_protocol::ActivityTier::Ephemeral),
        "standard" => Some(mxr_protocol::ActivityTier::Standard),
        "important" => Some(mxr_protocol::ActivityTier::Important),
        _ => None,
    }
}

/// The tier `s` names, or the caller's mistake: a tier the bridge can't
/// honour must not widen the filter.
fn query_tier(s: &str) -> Result<mxr_protocol::ActivityTier, BridgeError> {
    parse_tier(s).ok_or_else(|| BridgeError::BadRequest(format!("unknown activity tier '{s}'")))
}

fn query_to_filter(q: &ActivityListQuery) -> Result<mxr_protocol::ActivityFilter, BridgeError> {
    Ok(mxr_protocol::ActivityFilter {
        since: q.since,
        until: q.until,
        account_id: q.account.clone(),
        sources: q
            .source
            .iter()
            .map(|s| parse_source(s))
            .collect::<Result<_, _>>()?,
        actions: q.action.clone(),
        action_prefix: q.prefix.clone(),
        target_kind: q.target_kind.clone(),
        target_id: q.target_id.clone(),
        tiers: q
            .tier
            .iter()
            .map(|t| query_tier(t))
            .collect::<Result<_, _>>()?,
        query: q.query.clone(),
        include_redacted: q.include_redacted,
    })
}

fn parse_cursor_str(s: &str) -> Option<mxr_protocol::ActivityCursor> {
    let (ts, id) = s.split_once(',')?;
    Some(mxr_protocol::ActivityCursor {
        ts: ts.trim().parse().ok()?,
        id: id.trim().parse().ok()?,
    })
}

async fn list_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>, BridgeError> {
    let q = ActivityListQuery::parse(raw.as_deref())?;
    let filter = query_to_filter(&q)?;
    let cursor = q.cursor.as_deref().and_then(parse_cursor_str);
    let response = dispatch(
        &state,
        &headers,
        q.token.as_deref(),
        Request::ListActivity {
            filter,
            limit: q.limit,
            cursor,
        },
    )
    .await?;
    passthrough(response)
}

async fn count_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Result<Json<Value>, BridgeError> {
    let q = ActivityListQuery::parse(raw.as_deref())?;
    let filter = query_to_filter(&q)?;
    let response = dispatch(
        &state,
        &headers,
        q.token.as_deref(),
        Request::CountActivity { filter },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize)]
struct ActivityStatsQuery {
    #[serde(default)]
    token: Option<String>,
    since: i64,
    until: i64,
    group_by: String,
}

async fn activity_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ActivityStatsQuery>,
) -> Result<Json<Value>, BridgeError> {
    let group_by = match q.group_by.as_str() {
        "action" => mxr_protocol::ActivityStatGroupBy::Action,
        "day" => mxr_protocol::ActivityStatGroupBy::Day,
        "source" => mxr_protocol::ActivityStatGroupBy::Source,
        "target_kind" | "target-kind" | "targetkind" => {
            mxr_protocol::ActivityStatGroupBy::TargetKind
        }
        "hour" => mxr_protocol::ActivityStatGroupBy::Hour,
        other => {
            return Err(BridgeError::BadRequest(format!(
                "unknown group_by '{other}'"
            )))
        }
    };
    let response = dispatch(
        &state,
        &headers,
        q.token.as_deref(),
        Request::ActivityStats {
            since: q.since,
            until: q.until,
            group_by,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ExportActivityBody {
    #[serde(default)]
    token: Option<String>,
    filter: mxr_protocol::ActivityFilter,
    format: String,
    #[serde(default)]
    path: Option<String>,
}

async fn export_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ExportActivityBody>,
) -> Result<Json<Value>, BridgeError> {
    let format = match body.format.as_str() {
        "csv" => mxr_protocol::ActivityExportFormat::Csv,
        "json" => mxr_protocol::ActivityExportFormat::Json,
        "ndjson" => mxr_protocol::ActivityExportFormat::Ndjson,
        other => return Err(BridgeError::BadRequest(format!("unknown format '{other}'"))),
    };
    let response = dispatch(
        &state,
        &headers,
        body.token.as_deref(),
        Request::ExportActivity {
            filter: body.filter,
            format,
            path: body.path,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct RedactBody {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    ids: Vec<i64>,
    #[serde(default)]
    filter: Option<mxr_protocol::ActivityFilter>,
    #[serde(default)]
    dry_run: bool,
}

async fn redact_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RedactBody>,
) -> Result<Json<Value>, BridgeError> {
    ensure_authorized(&headers, body.token.as_deref(), &state.config.auth_token)?;
    if body.ids.is_empty() == body.filter.is_none() {
        return Err(BridgeError::BadRequest(
            "redact requires either `ids` or `filter`".into(),
        ));
    }
    let response = dispatch(
        &state,
        &headers,
        body.token.as_deref(),
        Request::RedactActivity {
            ids: body.ids,
            filter: body.filter,
            dry_run: body.dry_run,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct PruneBody {
    #[serde(default)]
    token: Option<String>,
    before_ts: i64,
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    dry_run: bool,
}

async fn prune_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PruneBody>,
) -> Result<Json<Value>, BridgeError> {
    let tier = body.tier.as_deref().and_then(parse_tier);
    let response = dispatch(
        &state,
        &headers,
        body.token.as_deref(),
        Request::PruneActivity {
            before_ts: body.before_ts,
            tier,
            dry_run: body.dry_run,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct PauseBody {
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    until_ts: Option<i64>,
}

async fn pause_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PauseBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        body.token.as_deref(),
        Request::PauseActivity {
            until_ts: body.until_ts,
        },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct ResumeBody {
    #[serde(default)]
    token: Option<String>,
}

async fn resume_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ResumeBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        body.token.as_deref(),
        Request::ResumeActivity,
    )
    .await?;
    passthrough(response)
}

async fn list_saved_activity_filters(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TokenOnlyQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        q.token.as_deref(),
        Request::ListSavedActivityFilters,
    )
    .await?;
    passthrough(response)
}

async fn get_saved_activity_filter(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Query(q): Query<TokenOnlyQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        q.token.as_deref(),
        Request::GetSavedActivityFilter { slug },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct UpsertSavedBody {
    #[serde(default)]
    token: Option<String>,
    slug: String,
    name: String,
    filter: mxr_protocol::ActivityFilter,
}

async fn upsert_saved_activity_filter(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UpsertSavedBody>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        body.token.as_deref(),
        Request::UpsertSavedActivityFilter {
            slug: body.slug,
            name: body.name,
            filter: body.filter,
        },
    )
    .await?;
    passthrough(response)
}

async fn delete_saved_activity_filter(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Query(q): Query<TokenOnlyQuery>,
) -> Result<Json<Value>, BridgeError> {
    let response = dispatch(
        &state,
        &headers,
        q.token.as_deref(),
        Request::DeleteSavedActivityFilter { slug },
    )
    .await?;
    passthrough(response)
}

#[derive(Debug, Deserialize, Default)]
struct TokenOnlyQuery {
    #[serde(default)]
    token: Option<String>,
}

pub fn extend_admin(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/ping", post(ping))
        .route("/shutdown", post(shutdown))
        .route("/events", get(list_events))
        .route("/events/count", get(count_events))
        .route("/events/categories", get(list_event_categories))
        .route("/logs", get(get_logs))
        .route("/activity", get(list_activity))
        .route("/activity/count", get(count_activity))
        .route("/activity/stats", get(activity_stats))
        .route("/activity/export", post(export_activity))
        .route("/activity/redact", post(redact_activity))
        .route("/activity/prune", post(prune_activity))
        .route("/activity/pause", post(pause_activity))
        .route("/activity/resume", post(resume_activity))
        .route(
            "/activity/saved",
            get(list_saved_activity_filters).post(upsert_saved_activity_filter),
        )
        .route(
            "/activity/saved/{slug}",
            get(get_saved_activity_filter).delete(delete_saved_activity_filter),
        )
}

pub fn extend_mail(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/messages/{message_id}/body", get(get_message_body))
        .route(
            "/messages/{message_id}/html-images",
            get(get_html_image_assets),
        )
        .route("/messages/{message_id}/inline-image", get(get_inline_image))
        .route(
            "/messages/{message_id}/headers",
            get(get_message_headers_ipc),
        )
        .route("/messages/{message_id}/flags", post(set_message_flags))
        .route("/export-search", post(export_search))
        .route("/drafts/orphaned", get(list_orphaned_drafts))
        .route("/drafts/sync-status", get(list_draft_sync_statuses))
        .route("/drafts/{draft_id}/sync-status", get(get_draft_sync_status))
        .route("/drafts/{draft_id}/retry-sync", post(retry_draft_sync))
        .route(
            "/drafts/{draft_id}/resolve-conflict",
            post(resolve_draft_conflict),
        )
        .route("/drafts/save-local", post(save_draft_local))
        .route(
            "/drafts/{draft_id}/reset-orphan",
            post(reset_orphaned_draft),
        )
        .route("/drafts/{draft_id}/send-stored", post(send_stored_draft))
        .route("/archive-operations/workspace", get(archive_workspace))
        .route("/recovery/status", get(recovery_status))
        .route("/recovery/activate", post(recovery_activate))
        .route("/recovery/prepare-draft", post(recovery_prepare))
        .route("/archive-operations/preview", post(archive_preview))
        .route("/archive-operations/submit", post(archive_submit))
        .route("/archive-operations/query", post(archive_query))
        .route("/send-outcomes/{operation_id}", get(get_send_outcome))
        .route(
            "/send-outcomes/{operation_id}/recover",
            post(recover_send_outcome),
        )
        .route("/drafts/{draft_id}/stored", delete(delete_draft_stored))
        .route("/signatures", get(list_signatures).post(set_signature))
        .route("/signature-defaults", get(list_signature_defaults))
        .route("/signatures/resolve", post(resolve_signature))
        .route("/signatures/default/clear", post(clear_signature_default))
        .route("/signatures/default", post(set_signature_default))
        .route("/signatures/{name}", delete(delete_signature))
        .route("/mutations/undo", post(undo_mutation))
        .route("/mutation-jobs", post(start_mutation_job))
        .merge(crate::selection_routes::router())
        .route("/jobs", get(list_jobs))
        .route("/jobs/{job_id}", get(get_job))
        .route("/count", get(count_messages))
        .route("/sync/status", get(sync_status))
        .route("/snoozed/{message_id}/wake", post(unsnooze))
        .route("/reply-later/{message_id}", post(set_reply_later))
        .route("/reply-later", get(list_reply_queue))
        .route("/reminders", post(set_auto_reminder))
        .route("/reminders/{message_id}", delete(cancel_auto_reminder))
        .route(
            "/scheduled-sends",
            get(list_scheduled_sends).post(schedule_send),
        )
        .route("/scheduled-sends/{draft_id}", delete(cancel_scheduled_send))
        .route("/snippets", get(list_snippets).post(set_snippet))
        .route("/snippets/{name}", delete(delete_snippet))
        .route("/sender", get(get_sender_profile))
        .route("/contacts/autocomplete", get(contacts_autocomplete))
        .route("/relationship", get(get_relationship_profile))
        .route("/relationship/rebuild", post(rebuild_relationship_profile))
        .route(
            "/relationships/rebuild",
            post(rebuild_relationship_profiles),
        )
        .route("/commitments", get(list_commitments))
        .route(
            "/commitments/{commitment_id}/resolve",
            post(resolve_commitment),
        )
        .route(
            "/commitments/{commitment_id}/reopen",
            post(reopen_commitment),
        )
        .route("/threads/{thread_id}/briefing", get(get_thread_briefing))
        .route("/contacts/briefing", get(get_recipient_briefing))
        .route("/contacts/expert", get(find_expert))
        .route("/screener/queue", get(list_screener_queue))
        .route(
            "/screener/decisions",
            get(list_screener_decisions)
                .post(set_screener_decision)
                .delete(clear_screener_decision),
        )
        .route("/threads/{thread_id}/summarize", post(summarize_thread))
        .route("/drafts/compose", post(draft_compose))
        .route("/drafts/refine", post(draft_refine))
        .route("/humanizer/score", post(humanizer_score))
        .route("/humanizer/rewrite", post(humanizer_rewrite))
}

pub fn extend_platform(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/analytics/wrapped", get(analytics_wrapped))
        .route(
            "/analytics/storage-breakdown",
            get(analytics_storage_breakdown),
        )
        .route(
            "/analytics/largest-messages",
            get(analytics_largest_messages),
        )
        .route("/analytics/stale-threads", get(analytics_stale_threads))
        .route(
            "/analytics/contact-asymmetry",
            get(analytics_contact_asymmetry),
        )
        .route("/analytics/contact-decay", get(analytics_contact_decay))
        .route("/analytics/response-time", get(analytics_response_time))
        .route(
            "/analytics/refresh-contacts",
            post(analytics_refresh_contacts),
        )
        .route("/analytics/rebuild", post(analytics_rebuild))
        .route("/saved-searches", get(list_saved_searches))
        .route(
            "/saved-searches/unread-counts",
            get(saved_search_unread_counts),
        )
        .route("/saved-searches/run", post(run_saved_search))
        .route("/accounts/config", get(list_accounts_config))
        .route("/accounts/authorize", post(authorize_account_config))
        .route("/accounts/repair", post(repair_account_config))
        .route("/accounts/{key}", delete(remove_account))
        .route("/accounts/{key}/disable", post(disable_account))
        .route("/accounts/{key}/identity", post(set_account_identity))
        .route(
            "/accounts/{account_id}/addresses",
            get(list_account_addresses),
        )
        .route(
            "/accounts/{account_id}/addresses",
            post(add_account_address),
        )
        .route(
            "/accounts/{account_id}/addresses/remove",
            post(remove_account_address),
        )
        .route(
            "/accounts/{account_id}/addresses/primary",
            post(set_primary_account_address),
        )
        .route("/semantic/enable", post(semantic_enable))
        .route("/semantic/backfill", post(semantic_backfill))
        .route("/semantic/profiles/install", post(semantic_install_profile))
        .route("/semantic/profiles/use", post(semantic_use_profile))
        .route("/voice", get(get_user_voice))
        .route("/voice/rebuild", post(rebuild_user_voice))
}

#[cfg(test)]
mod contact_ranking {
    use super::{match_rank, ContactSuggestion};

    #[test]
    fn a_whole_name_comes_before_a_longer_one_and_a_match_inside_a_word() {
        let rank = |name: Option<&str>, email: &str| {
            match_rank(
                &ContactSuggestion {
                    name: name.map(str::to_string),
                    email: email.into(),
                },
                "sam",
            )
        };
        assert_eq!(rank(Some("Sam Okafor"), "s.okafor@example.com"), 0);
        assert_eq!(rank(None, "sam@example.com"), 0);
        assert_eq!(rank(Some("Samir Patel"), "sp@example.com"), 1);
        assert_eq!(rank(Some("Balsam Shop"), "hello@example.com"), 2);
        assert_eq!(rank(Some("Ann Lee"), "ann@sample.com"), 2);
    }
}

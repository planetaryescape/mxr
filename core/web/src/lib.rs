#![cfg_attr(
    test,
    expect(
        clippy::panic,
        clippy::unwrap_used,
        reason = "tests use panic and unwrap for direct fixture failures"
    )
)]

mod arrival_routes;
mod assistant_routes;
mod changes_routes;
mod chime_routes;
mod chrome;
mod compose_assist_routes;
mod envelope_list;
mod freshness_routes;
mod inline_images;
mod insight_routes;
mod keymap_routes;
mod legacy;
mod mail_views;
mod mailbox_threads;
mod messages_routes;
mod middleware;
mod mode_routes;
mod openapi;
mod openapi_narrow;
mod openapi_owner;
mod openapi_schemas;
mod place_routes;
mod promise_routes;
mod reading_routes;
mod record_routes;
mod remote_admin;
mod remote_authority;
mod remote_browser;
pub mod remote_gateway;
#[cfg(test)]
mod remote_gateway_tests;
mod remote_passkey;
mod remote_push;
mod request_types;
mod routes_v6;
mod row_labels;
mod selection_routes;
#[cfg(feature = "web-ui")]
mod spa;
mod thread_context_routes;
mod time_routes;
mod todo_routes;
mod updates_routes;
mod workspace_owner;

pub use openapi::ApiDoc;

use axum::{
    extract::ws::{Message as WebSocketMessage, WebSocket, WebSocketUpgrade},
    extract::{ConnectInfo, Path as AxumPath, Query, State},
    http::HeaderMap,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
#[cfg(test)]
use base64::Engine as _;
use chrome::{ack_mutation, ack_request, build_bridge_chrome, load_mailbox_selection};
use chrono::{DateTime, Utc};
use envelope_list::{
    attachment_search_rows, format_date_full, format_date_label, format_relative_label,
    group_envelopes, group_row_views, list_bodies_by_message_ids, list_envelopes_by_message_ids,
    mailbox_message_rows, mailbox_thread_rows, message_row_view_with_labels, reorder_envelopes,
    thread_reader_mode,
};
use mail_views::{
    MailboxCounts, MailboxPage, MailboxResponse, SearchPage, ThreadContextView, ThreadResponse,
};
use mxr_compose::{
    frontmatter::{parse_compose_file, render_compose_file, ComposeFrontmatter},
    render::render_markdown,
    validate_draft, ComposeKind, ComposeValidation,
};
use mxr_config::load_config;
use mxr_core::{
    id::LabelId,
    id::{AccountId, DraftId, MessageId, ThreadId},
    types::{
        Draft, DraftContent, Envelope, Label, MessageBody, ReplyHeaders, SearchMode, Snoozed,
        SortOrder, SubscriptionSummary,
    },
};
use mxr_protocol::{IpcPayload, Request, ResponseData};
use mxr_sdk::ClientError;
use request_types::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::net::TcpListener;
use utoipa_swagger_ui::SwaggerUi;
use uuid::Uuid;

static NEXT_BRIDGE_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct WebServerConfig {
    pub socket_path: PathBuf,
    pub auth_token: String,
    /// Origins allowed for CORS in addition to the loopback defaults
    /// (`http://localhost`, `http://mxr.localhost`, `http://127.0.0.1`,
    /// and their HTTPS forms). Empty by default. Configurable via
    /// `[bridge].cors_allowlist` in `~/.config/mxr/config.toml`.
    pub cors_allowlist: Vec<String>,
    /// Hostnames allowed in the HTTP `Host` header in addition to the
    /// loopback defaults. Empty by default; reserved for future
    /// non-loopback remote bridge mode.
    pub host_allowlist: Vec<String>,
    /// When true, `GET /api/v1/auth/local-token` returns the bridge token
    /// to callers whose TCP peer is a loopback IP. Lets the web SPA
    /// bootstrap on the same machine without a manual paste. Set to false
    /// for paranoid setups that want a strict bearer handshake even on
    /// loopback. See `[bridge].auto_local_token` in config.
    pub auto_local_token: bool,
}

impl WebServerConfig {
    pub fn new(socket_path: PathBuf, auth_token: String) -> Self {
        Self {
            socket_path,
            auth_token,
            cors_allowlist: Vec::new(),
            host_allowlist: Vec::new(),
            auto_local_token: true,
        }
    }

    pub fn with_cors_allowlist(mut self, origins: Vec<String>) -> Self {
        self.cors_allowlist = origins;
        self
    }

    pub fn with_host_allowlist(mut self, hosts: Vec<String>) -> Self {
        self.host_allowlist = hosts;
        self
    }

    pub fn with_auto_local_token(mut self, enabled: bool) -> Self {
        self.auto_local_token = enabled;
        self
    }
}

/// Routes under `/api/v1/admin/*` — daemon health, diagnostics, status.
mod admin_handlers;
mod auth;
pub mod platform;
mod router;
use admin_handlers::{diagnostics, generate_bug_report, shell, status};
use auth::*;
pub use platform::{bridge_identity_proof, verify_bridge_identity_proof, LoopbackPeerVerifier};
pub use router::{app, bind_and_serve, bind_listener, serve, DEFAULT_BRIDGE_PORT};
#[derive(Clone)]
struct AppState {
    config: WebServerConfig,
    bound_local_addr: Option<SocketAddr>,
    peer_verifier: std::sync::Arc<dyn platform::LoopbackPeerVerifier>,
    compose_files: std::sync::Arc<
        tokio::sync::Mutex<HashMap<PathBuf, std::sync::Arc<tokio::sync::Mutex<()>>>>,
    >,
    active_compose_sessions: std::sync::Arc<tokio::sync::Mutex<HashMap<String, PathBuf>>>,
    sse_heartbeat: Duration,
}

impl AppState {
    fn new(config: WebServerConfig) -> Self {
        Self::with_local_addr_and_verifier(config, None, platform::default_loopback_peer_verifier())
    }

    fn with_local_addr(config: WebServerConfig, bound_local_addr: Option<SocketAddr>) -> Self {
        Self::with_local_addr_and_verifier(
            config,
            bound_local_addr,
            platform::default_loopback_peer_verifier(),
        )
    }

    fn with_local_addr_and_verifier(
        config: WebServerConfig,
        bound_local_addr: Option<SocketAddr>,
        peer_verifier: std::sync::Arc<dyn platform::LoopbackPeerVerifier>,
    ) -> Self {
        Self {
            config,
            bound_local_addr,
            peer_verifier,
            compose_files: Default::default(),
            active_compose_sessions: Default::default(),
            sse_heartbeat: changes_routes::DEFAULT_SSE_HEARTBEAT,
        }
    }

    #[cfg(test)]
    fn with_sse_heartbeat(mut self, interval: Duration) -> Self {
        self.sse_heartbeat = interval;
        self
    }

    async fn lock_compose_file(
        &self,
        path: &Path,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, BridgeError> {
        if let Some(parent) = remote_browser::session_id() {
            remote_browser::validate_compose_path(path, &parent)
                .await
                .map_err(|_| BridgeError::Unauthorized)?;
        }
        let key = tokio::fs::canonicalize(path)
            .await
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => BridgeError::RemoteTarget {
                    status: StatusCode::GONE,
                    message: "This draft was closed in another window".into(),
                    code: "draft_gone".into(),
                },
                _ => BridgeError::Ipc(error.to_string()),
            })?;
        let lock = self
            .compose_files
            .lock()
            .await
            .entry(key)
            .or_default()
            .clone();
        Ok(lock.lock_owned().await)
    }
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct ComposeIssueView {
    severity: &'static str,
    message: String,
}

async fn mailbox(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<MailboxQuery>,
) -> Result<Json<MailboxResponse>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    let lens = query.lens();
    let account_id = query.account.as_deref().map(parse_account_id).transpose()?;
    let chrome = build_bridge_chrome(&state.config.socket_path, &lens, account_id.as_ref()).await?;
    let view = query.view;
    let thread_page = if view == MailboxView::Threads {
        mailbox_threads::load_thread_page(
            &state.config.socket_path,
            &chrome,
            &lens,
            account_id.as_ref(),
            query.limit,
            query.offset,
        )
        .await?
    } else {
        None
    };
    let (lens_label, counts, mut rows, row_envelopes, page_size, degraded, more) = match thread_page
    {
        Some(page) => (
            page.lens_label,
            page.counts,
            page.rows,
            page.row_envelopes,
            page.thread_count as u32,
            page.degraded,
            page.has_more,
        ),
        None => {
            let mailbox = load_mailbox_selection(
                &state.config.socket_path,
                &chrome,
                &lens,
                account_id.as_ref(),
                query.limit,
                query.offset,
            )
            .await?;
            let page_size = mailbox.envelopes.len() as u32;
            let rows = if view == MailboxView::Threads && lens.kind == MailboxLensKind::SavedSearch
            {
                mailbox_threads::matched_thread_rows(
                    &state.config.socket_path,
                    account_id.as_ref(),
                    &mailbox.envelopes,
                    &chrome.labels,
                )
                .await?
            } else {
                let mut rows = match view {
                    MailboxView::Threads => mailbox_thread_rows(mailbox.envelopes.clone()),
                    MailboxView::Messages => mailbox_message_rows(mailbox.envelopes.clone()),
                };
                let catalog = row_labels::LabelCatalog::load(
                    &state.config.socket_path,
                    &mailbox.envelopes,
                    &chrome.labels,
                )
                .await;
                row_labels::annotate_row_labels(&mut rows, &mailbox.envelopes, &catalog);
                rows
            };
            (
                mailbox.lens_label,
                mailbox.counts,
                rows,
                mailbox.envelopes,
                page_size,
                mailbox.degraded,
                mailbox.has_more,
            )
        }
    };
    let commitment_counts = open_commitment_counts(&state.config.socket_path, &row_envelopes).await;
    annotate_open_commitment_counts(&mut rows, &commitment_counts);
    let groups = group_row_views(rows);
    let supports_pagination = matches!(
        lens.kind,
        MailboxLensKind::Inbox
            | MailboxLensKind::AllMail
            | MailboxLensKind::Starred
            | MailboxLensKind::Label
            | MailboxLensKind::Category
            | MailboxLensKind::SavedSearch
    ) || (lens.kind == MailboxLensKind::Subscription
        && (view == MailboxView::Threads || lens.sender_email.is_some()));
    let has_more = supports_pagination && more.unwrap_or(page_size == query.limit);
    let next_offset = has_more.then(|| query.offset.saturating_add(query.limit));
    Ok(Json(MailboxResponse {
        shell: chrome.shell,
        sidebar: chrome.sidebar,
        mailbox: MailboxPage {
            lens_label,
            view,
            counts,
            has_more,
            next_offset,
            groups,
            degraded: degraded.map(Into::into),
        },
    }))
}

async fn open_commitment_counts(
    socket_path: &Path,
    envelopes: &[Envelope],
) -> HashMap<(String, String), u32> {
    const ANNOTATION_TIMEOUT: Duration = Duration::from_millis(250);

    let account_ids = envelopes
        .iter()
        .map(|envelope| envelope.account_id.clone())
        .collect::<HashSet<_>>();
    let mut counts = HashMap::new();

    for account_id in account_ids {
        let response = tokio::time::timeout(
            ANNOTATION_TIMEOUT,
            ipc_request(
                socket_path,
                Request::ListCommitments {
                    account_id,
                    email: None,
                    status: Some(mxr_protocol::CommitmentStatusData::Open),
                },
            ),
        )
        .await;
        let Ok(Ok(ResponseData::CommitmentList { commitments })) = response else {
            continue;
        };
        for commitment in commitments {
            *counts
                .entry((
                    commitment.account_id.to_string(),
                    commitment.thread_id.to_string(),
                ))
                .or_insert(0) += 1;
        }
    }

    counts
}

fn annotate_open_commitment_counts(
    rows: &mut [(DateTime<Utc>, chrome::MessageRowView)],
    counts: &HashMap<(String, String), u32>,
) {
    for (_, row) in rows {
        let count = counts
            .get(&(row.account_id.clone(), row.thread_id.clone()))
            .copied()
            .unwrap_or(0);
        if count > 0 {
            row.open_commitment_count = Some(count);
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct ThreadQuery {
    #[serde(default)]
    token: Option<String>,
    /// Page size; omitted keeps the old whole-thread response.
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    before: Option<String>,
    #[serde(default)]
    after: Option<String>,
    /// The page ending at this message, for a deep link to an old message.
    #[serde(default)]
    focus: Option<String>,
}

async fn thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ThreadQuery>,
    AxumPath(thread_id): AxumPath<String>,
) -> Result<Json<ThreadResponse>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    let thread_id = parse_thread_id(&thread_id)?;
    let window = query
        .limit
        .map(|limit| {
            let optional = |value: Option<&str>| -> Result<Option<MessageId>, BridgeError> {
                value.map(parse_message_id).transpose()
            };
            Ok(mxr_protocol::ThreadWindow {
                limit,
                before: optional(query.before.as_deref())?,
                after: optional(query.after.as_deref())?,
                focus: optional(query.focus.as_deref())?,
            })
        })
        .transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::GetThread { thread_id, window },
    )
    .await?
    {
        ResponseData::Thread {
            thread,
            messages,
            summary,
        } => {
            let labels = async {
                match ipc_request(
                    &state.config.socket_path,
                    Request::ListLabels {
                        account_id: Some(thread.account_id.clone()),
                        all_accounts: false,
                    },
                )
                .await?
                {
                    ResponseData::Labels { labels } => Ok(labels),
                    _ => Err(BridgeError::UnexpectedResponse),
                }
            };
            let bodies = async {
                match ipc_request(
                    &state.config.socket_path,
                    Request::ListBodies {
                        message_ids: messages
                            .iter()
                            .map(|message| message.id.clone())
                            .collect::<Vec<MessageId>>(),
                    },
                )
                .await?
                {
                    ResponseData::Bodies { bodies, failures } => Ok((bodies, failures)),
                    _ => Err(BridgeError::UnexpectedResponse),
                }
            };
            let (labels, (bodies, body_failures)) = tokio::try_join!(labels, bodies)?;

            let attachment_count = bodies
                .iter()
                .map(|body| body.attachments.len())
                .sum::<usize>();
            let invite_count = bodies
                .iter()
                .filter(|body| body.metadata.calendar.is_some())
                .count();
            let total_messages = thread.message_ids.len() as u32;
            let has_earlier = messages
                .first()
                .is_some_and(|message| thread.message_ids.first() != Some(&message.id));
            let has_later = messages
                .last()
                .is_some_and(|message| thread.message_ids.last() != Some(&message.id));
            let earlier_before = if has_earlier {
                messages.first().map(|message| message.id.to_string())
            } else {
                None
            };
            let later_after = if has_later {
                messages.last().map(|message| message.id.to_string())
            } else {
                None
            };

            Ok(Json(ThreadResponse {
                total_messages,
                has_earlier,
                earlier_before,
                has_later,
                later_after,
                messages: messages
                    .iter()
                    .map(|message| message_row_view_with_labels(message, &labels))
                    .collect(),
                body_failures,
                summary,
                reader_mode: thread_reader_mode(&bodies).into(),
                right_rail: ThreadContextView {
                    title: "Thread context".into(),
                    items: vec![
                        format!("{} messages", thread.message_count),
                        format!("{} unread", thread.unread_count),
                        format!("{} participants", thread.participants.len()),
                        if attachment_count == 0 {
                            "No attachments".to_string()
                        } else {
                            format!("{attachment_count} attachments")
                        },
                        if invite_count == 0 {
                            "No calendar invites".to_string()
                        } else if invite_count == 1 {
                            "1 calendar invite".to_string()
                        } else {
                            format!("{invite_count} calendar invites")
                        },
                    ],
                },
                thread,
                bodies,
            }))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn export_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(thread_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ExportThread {
            thread_id: parse_thread_id(&thread_id)?,
            format: mxr_core::types::ExportFormat::Markdown,
        },
    )
    .await?
    {
        ResponseData::ExportResult { content } => Ok(Json(json!({ "content": content }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchPage>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    if query.q.trim().is_empty() {
        return Ok(Json(SearchPage {
            scope: query.scope.unwrap_or_else(|| "threads".to_string()),
            sort: query.sort.unwrap_or_else(|| "recent".to_string()),
            mode: query.mode.unwrap_or_default(),
            total: 0,
            has_more: false,
            next_offset: None,
            groups: vec![],
            explain: Some(None),
            degraded: None,
            llm_calls: None,
            prompt_version: None,
        }));
    }

    let sort = match query.sort.as_deref() {
        None => None,
        Some("relevant") => Some(SortOrder::Relevance),
        Some("oldest") => Some(SortOrder::DateAsc),
        Some(_) => Some(SortOrder::DateDesc),
    };

    let scope = query.scope.as_deref().unwrap_or("threads");
    if scope == "triage" {
        return triage_response(state, query).await;
    }
    let account_id = query.account.as_deref().map(parse_account_id).transpose()?;
    let thread_scope = scope == "threads";
    let attachment_scope = scope == "attachments";

    match ipc_request(
        &state.config.socket_path,
        Request::Search {
            query: query.q,
            limit: query.limit.unwrap_or_else(default_limit),
            offset: query.offset,
            account_id: account_id.clone(),
            mode: query.mode,
            sort,
            explain: query.explain,
            limit_from_config: query.limit.is_none(),
        },
    )
    .await?
    {
        ResponseData::SearchResults {
            results,
            explain,
            has_more,
            total,
            next_offset,
            limit: _,
            degraded,
        } => {
            let response_total = if thread_scope {
                results
                    .iter()
                    .map(|result| &result.thread_id)
                    .collect::<HashSet<_>>()
                    .len() as u32
            } else {
                total
            };
            let message_ids = results
                .iter()
                .map(|result| result.message_id.clone())
                .collect::<Vec<_>>();
            let envelopes = if message_ids.is_empty() {
                Vec::new()
            } else {
                match ipc_request(
                    &state.config.socket_path,
                    Request::ListEnvelopesByIds {
                        message_ids: message_ids.clone(),
                    },
                )
                .await?
                {
                    ResponseData::Envelopes { envelopes } => {
                        reorder_envelopes(envelopes, &message_ids)
                    }
                    _ => return Err(BridgeError::UnexpectedResponse),
                }
            };
            let bodies = if attachment_scope {
                list_bodies_by_message_ids(&state.config.socket_path, &message_ids).await?
            } else {
                Vec::new()
            };
            let groups = if thread_scope {
                group_row_views(
                    mailbox_threads::matched_thread_rows(
                        &state.config.socket_path,
                        account_id.as_ref(),
                        &envelopes,
                        &[],
                    )
                    .await?,
                )
            } else {
                let catalog =
                    row_labels::LabelCatalog::load(&state.config.socket_path, &envelopes, &[])
                        .await;
                if attachment_scope {
                    let mut rows = attachment_search_rows(&envelopes, &bodies);
                    row_labels::annotate_row_labels(&mut rows, &envelopes, &catalog);
                    group_row_views(rows)
                } else {
                    group_envelopes(envelopes, &catalog)
                }
            };

            Ok(Json(SearchPage {
                scope: query.scope.unwrap_or_else(|| "threads".to_string()),
                sort: query.sort.unwrap_or_else(|| "default".to_string()),
                mode: query.mode.unwrap_or_default(),
                total: response_total,
                has_more,
                next_offset,
                groups,
                explain: Some(explain),
                degraded: degraded.map(Into::into),
                llm_calls: None,
                prompt_version: None,
            }))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn triage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchPage>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    triage_response(state, query).await
}

async fn triage_response(
    state: AppState,
    query: SearchQuery,
) -> Result<Json<SearchPage>, BridgeError> {
    if query.q.trim().is_empty() {
        return Ok(Json(SearchPage {
            scope: "triage".into(),
            sort: query.sort.unwrap_or_else(|| "recent".to_string()),
            mode: query.mode.unwrap_or_default(),
            total: 0,
            has_more: false,
            next_offset: None,
            groups: vec![],
            llm_calls: Some(0),
            explain: None,
            degraded: None,
            prompt_version: None,
        }));
    }

    let mode = query.mode;
    let account_id = query.account.as_deref().map(parse_account_id).transpose()?;
    let response = ipc_request(
        &state.config.socket_path,
        Request::TriageSearch {
            query: query.q,
            limit: query.limit.unwrap_or_else(default_limit),
            offset: query.offset,
            account_id,
            mode,
            sort: Some(SortOrder::DateDesc),
        },
    )
    .await?;
    let ResponseData::TriageResults {
        mut messages,
        total,
        has_more,
        next_offset,
        llm_calls,
        prompt_version,
    } = response
    else {
        return Err(BridgeError::UnexpectedResponse);
    };

    if let Some(verdict) = query.verdict.as_deref() {
        let verdict = verdict.to_ascii_uppercase();
        messages.retain(|message| message.verdict_token == verdict);
    }
    if query.sort.as_deref() == Some("verdict") {
        messages.sort_by_key(|message| message.verdict);
    }

    let message_ids = messages
        .iter()
        .map(|message| message.message_id.clone())
        .collect::<Vec<_>>();
    let envelopes = if message_ids.is_empty() {
        Vec::new()
    } else {
        match ipc_request(
            &state.config.socket_path,
            Request::ListEnvelopesByIds {
                message_ids: message_ids.clone(),
            },
        )
        .await?
        {
            ResponseData::Envelopes { envelopes } => reorder_envelopes(envelopes, &message_ids),
            _ => return Err(BridgeError::UnexpectedResponse),
        }
    };
    let triage_by_message = messages
        .iter()
        .map(|message| (message.message_id.to_string(), message))
        .collect::<HashMap<_, _>>();
    let catalog = row_labels::LabelCatalog::load(&state.config.socket_path, &envelopes, &[]).await;
    let mut rows = envelopes
        .iter()
        .map(|envelope| {
            let mut row = message_row_view_with_labels(envelope, &[]);
            if let Some(message) = triage_by_message.get(&envelope.id.to_string()) {
                row.triage_verdict = Some(message.verdict_token.clone());
                row.triage_reason = Some(message.reason.clone());
                row.triage_line = Some(message.verdict_line.clone());
            }
            (envelope.date, row)
        })
        .collect::<Vec<_>>();
    row_labels::annotate_row_labels(&mut rows, &envelopes, &catalog);

    Ok(Json(SearchPage {
        scope: "triage".into(),
        sort: query.sort.unwrap_or_else(|| "recent".to_string()),
        mode: mode.unwrap_or_default(),
        total,
        has_more,
        next_offset,
        groups: group_row_views(rows),
        llm_calls: Some(llm_calls),
        explain: None,
        degraded: None,
        prompt_version: Some(prompt_version),
    }))
}

async fn search_groups(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    let group_by = query
        .group_by
        .unwrap_or(mxr_protocol::SearchAggregationGroupBy::From);
    if query.q.trim().is_empty() {
        return Ok(Json(json!({
            "query": query.q,
            "group_by": group_by.as_str(),
            "total": 0,
            "groups": [],
        })));
    }
    let account_id = query.account.as_deref().map(parse_account_id).transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::SearchAggregation {
            query: query.q,
            account_id,
            mode: query.mode,
            group_by,
            limit: Some(query.limit.unwrap_or_else(default_limit)),
        },
    )
    .await?
    {
        ResponseData::SearchAggregation {
            query,
            group_by,
            total,
            groups,
        } => Ok(Json(json!({
            "query": query,
            "group_by": group_by.as_str(),
            "total": total,
            "groups": groups,
        }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn start_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionStartRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    if matches!(
        &request.kind,
        ComposeSessionKindRequest::Reply | ComposeSessionKindRequest::ReplyAll
    ) {
        let message_id = request
            .message_id
            .as_deref()
            .ok_or_else(|| BridgeError::BadRequest("compose reply missing message_id".into()))?;
        let envelope = envelope_for_message(&state.config.socket_path, message_id).await?;
        let response = ipc_request(
            &state.config.socket_path,
            Request::EnsureReplyDraft {
                message_id: envelope.id,
                reply_all: matches!(&request.kind, ComposeSessionKindRequest::ReplyAll),
                dry_run: false,
            },
        )
        .await?;
        let draft = match response {
            ResponseData::Draft { draft } => draft,
            _ => return Err(BridgeError::UnexpectedResponse),
        };
        let mut session = match restore_saved_draft_session(&state, draft.id).await? {
            RestoredComposeSession::Editable(session) => session,
            RestoredComposeSession::HtmlNotEditable { preview_html } => {
                return Ok(Json(
                    json!({ "htmlNotEditable": true, "previewHtml": preview_html }),
                ));
            }
        };
        session["kind"] = json!(match draft.intent {
            mxr_core::DraftIntent::Reply => "reply",
            mxr_core::DraftIntent::ReplyAll => "reply_all",
            _ => "new",
        });
        return Ok(Json(json!({ "session": session })));
    }
    let session = create_compose_session(&state.config.socket_path, request).await?;
    Ok(Json(json!({ "session": session })))
}

async fn set_compose_audience(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionAudienceRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let path = Path::new(&request.draft_path);
    let _compose_guard = state.lock_compose_file(path).await?;
    workspace_owner::require_sidecar(path).await?;
    require_canonical_compose(path).await?;
    let metadata = read_draft_session_metadata(path).await?.ok_or_else(|| {
        BridgeError::BadRequest("compose session is missing its draft identity".into())
    })?;
    let draft_id = parse_draft_id(&request.draft_id)?;
    if metadata.id != draft_id || metadata.revision != Some(request.expected_revision) {
        return Err(BridgeError::DraftConflict {
            message: "This draft was changed in another window".into(),
            details: Some(
                json!({ "expected_revision": request.expected_revision, "current_revision": metadata.revision }),
            ),
        });
    }
    let original = read_compose_file(path).await?;
    let (existing, body) = parse_compose_content(&original)?;
    let canonical_before = match ipc_request(
        &state.config.socket_path,
        Request::GetDraft {
            draft_id: draft_id.clone(),
        },
    )
    .await?
    {
        ResponseData::Draft { draft } => draft,
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    if canonical_before.revision != Some(request.expected_revision) {
        return Err(BridgeError::DraftConflict {
            message: "This draft was changed in another window".into(),
            details: Some(json!({
                "expected_revision": request.expected_revision,
                "current_revision": canonical_before.revision,
            })),
        });
    }
    match &canonical_before.content {
        mxr_core::DraftContent::Markdown { source } if source == &body => {}
        mxr_core::DraftContent::Markdown { .. } => {
            return Err(BridgeError::DraftConflict {
                message: "This draft was changed in another window. Copy your text before you change who gets it".into(),
                details: Some(json!({ "expected_revision": request.expected_revision })),
            });
        }
        mxr_core::DraftContent::Html { .. } => {
            return Err(BridgeError::BadRequest(
                "HTML drafts cannot be edited in the markdown composer".into(),
            ));
        }
    }
    let response = ipc_request(
        &state.config.socket_path,
        Request::SetReplyDraftAudience {
            draft_id,
            reply_all: request.reply_all,
            expected_revision: request.expected_revision,
            dry_run: request.dry_run,
        },
    )
    .await?;
    let draft = match response {
        ResponseData::Draft { draft } => draft,
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    let account = account_summary(&state.config.socket_path, &draft.account_id).await?;
    let mut frontmatter = mxr_compose::draft_codec::frontmatter_from_draft(&draft, &account.email);
    frontmatter.attach = existing.attach;
    frontmatter.signature = existing.signature;
    let context = extract_compose_context(&original);
    let rendered = render_compose_file(&frontmatter, &body, context.as_deref())
        .map_err(|error| BridgeError::Ipc(error.to_string()))?;
    if request.dry_run {
        let mut session = compose_session_from_snapshot(path, &rendered, Some(&draft))?;
        session["accountId"] = json!(account.account_id);
        session["kind"] = json!(match draft.intent {
            mxr_core::DraftIntent::Reply => "reply",
            mxr_core::DraftIntent::ReplyAll => "reply_all",
            _ => "new",
        });
        return Ok(Json(json!({ "session": session })));
    }
    if let Err(error) = async {
        replace_compose_file(path, rendered.clone()).await?;
        write_draft_session_metadata(path, &draft).await
    }
    .await
    {
        let recovery = preserve_compose_snapshot(path, &original, &draft).await;
        if let Err(failure) = replace_compose_file(path, original).await {
            tracing::warn!(error = %failure, "could not restore compose file after audience update failure");
        }
        return Err(error.with_compose_evidence(Some(&draft), recovery.ok()));
    }
    let mut session = compose_session_from_snapshot(path, &rendered, Some(&draft))?;
    session["accountId"] = json!(account.account_id);
    session["kind"] = json!(match draft.intent {
        mxr_core::DraftIntent::Reply => "reply",
        mxr_core::DraftIntent::ReplyAll => "reply_all",
        _ => "new",
    });
    Ok(Json(json!({ "session": session })))
}

async fn refresh_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionPathRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    let path = Path::new(&request.draft_path);
    workspace_owner::require_sidecar(path).await?;
    let content = read_compose_file(path).await?;
    if let Some(expected) = &request.expected_attachments {
        let (frontmatter, _) = parse_compose_content(&content)?;
        if &frontmatter.attach != expected {
            return Err(BridgeError::ArchiveConflict {
                message: "The recovery file has different attachments from your retained editor. Your private selection is preserved; review it before reopening another copy.".into(),
                kind: mxr_protocol::IpcErrorKind::InvalidRequest,
                code: "compose_attachment_conflict".into(),
                details: None,
            });
        }
    }
    let session = if let Some(source) = compose_recovery_source(path).await? {
        let draft = read_draft_session_metadata(path)
            .await?
            .ok_or_else(|| BridgeError::BadRequest("recovery metadata is missing".into()))?;
        let copied = preserve_compose_snapshot(Path::new(&source), &content, &draft).await?;
        load_compose_session(Path::new(&copied.draft_path)).await?
    } else {
        load_compose_session(path).await?
    };
    Ok(Json(json!({ "session": session })))
}

async fn restore_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionRestoreRequest>,
) -> Result<Response, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let restored = restore_saved_draft_session(&state, parse_draft_id(&request.draft_id)?).await?;
    Ok(match restored {
        RestoredComposeSession::Editable(session) => {
            Json(json!({ "session": session })).into_response()
        }
        RestoredComposeSession::HtmlNotEditable { preview_html } => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": "this draft has an HTML body, which the markdown compose editor \
                          cannot edit. Edit the HTML source and re-create the draft with \
                          `mxr compose --html-file <path>`.",
                "code": "html_draft_not_editable",
                "previewHtml": preview_html,
            })),
        )
            .into_response(),
    })
}

async fn update_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionUpdateRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    let request_id = bridge_request_id(&headers);
    let path = Path::new(&request.draft_path);
    workspace_owner::require_sidecar(path).await?;
    let draft_file = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("unknown");
    tracing::debug!(
        request_id,
        endpoint = "compose/update",
        draft_file,
        draft_exists = path.exists(),
        "bridge compose update requested"
    );
    let content = match read_compose_file(path).await {
        Ok(content) => content,
        Err(error) => {
            tracing::warn!(
                request_id,
                endpoint = "compose/update",
                draft_file,
                stage = "read",
                error_kind = bridge_error_kind(&error),
                missing_file = bridge_error_is_missing_file(&error),
                draft_exists = path.exists(),
                "bridge compose update failed"
            );
            return Err(error);
        }
    };
    let (existing_frontmatter, file_body) = parse_compose_content(&content)?;
    let body = request.body.unwrap_or(file_body);
    let context = if existing_frontmatter.forward_source.is_some() {
        None
    } else {
        extract_compose_context(&content)
    };
    let updated = ComposeFrontmatter {
        to: request.to,
        cc: request.cc,
        bcc: request.bcc,
        subject: request.subject,
        from: request.from,
        in_reply_to: extract_in_reply_to(&content)?,
        intent: existing_frontmatter.intent,
        references: extract_references(&content)?,
        thread_id: extract_thread_id(&content)?,
        attach: request.attach,
        signature: existing_frontmatter.signature,
        forward_source: existing_frontmatter.forward_source,
    };
    let rendered = render_compose_file(&updated, &body, context.as_deref())
        .map_err(|error| BridgeError::Ipc(error.to_string()))?;
    let metadata = match read_draft_session_metadata(path).await? {
        Some(metadata) => metadata,
        None => {
            replace_compose_file(path, rendered).await?;
            return Err(BridgeError::BadRequest(
                "compose session is missing its draft identity; reopen it".into(),
            ));
        }
    };
    let fallback_account_id;
    let account_id = match request.account_id.as_deref() {
        Some(id) => id,
        None => {
            fallback_account_id = metadata.account_id.to_string();
            fallback_account_id.as_str()
        }
    };
    let mut candidate = compose_draft_from_snapshot(
        &request.draft_path,
        account_id,
        Some(metadata.id.clone()),
        ComposeDraftValidation::Incomplete,
        &rendered,
        Some(metadata.clone()),
    )
    .await?;
    candidate.revision = request.expected_revision;
    if let Some(source) = compose_recovery_source(path).await? {
        if request.expected_revision != metadata.revision {
            return Err(BridgeError::BadRequest(
                "recovery revision does not match its observed token".into(),
            ));
        }
        let (rendered, candidate, copied) =
            copy_recovery_attachments(path, &rendered, &candidate).await?;
        if let Err(error) = async {
            replace_compose_file(path, rendered.clone()).await?;
            write_recovery_metadata(path, &candidate, &source).await
        }
        .await
        {
            if replace_compose_file(path, content).await.is_ok() {
                for attachment in copied {
                    remove_copied_attachment(&attachment).await;
                }
            }
            return Err(error);
        }
        let mut session = compose_session_from_snapshot(path, &rendered, Some(&candidate))?;
        session["recoverySourcePath"] = json!(source);
        if request.retry_recovery {
            let retry = preserve_compose_snapshot(path, &rendered, &candidate).await?;
            let retry_path = Path::new(&retry.draft_path);
            let retry_content = read_compose_file(retry_path).await?;
            let retry_draft = read_draft_session_metadata(retry_path)
                .await?
                .ok_or(BridgeError::UnexpectedResponse)?;
            let accepted = submit_compose_draft(
                &state.config.socket_path,
                retry_draft,
                request.expected_revision,
            )
            .await?;
            let committed = async {
                let canonical_content =
                    compose_content_with_accepted_attachments(&retry_content, &accepted)?;
                replace_compose_file(retry_path, canonical_content.clone()).await?;
                write_draft_session_metadata(retry_path, &accepted).await?;
                Ok::<_, BridgeError>(canonical_content)
            }
            .await;
            let canonical_content = committed.map_err(|error| {
                error.with_compose_evidence(Some(&accepted), Some(retry.clone()))
            })?;
            session =
                compose_session_from_snapshot(retry_path, &canonical_content, Some(&accepted))?;
            session["preservedRecoveryPath"] = json!(request.draft_path);
        }
        return Ok(Json(json!({ "session": session })));
    }
    if request.retry_recovery {
        return Err(BridgeError::BadRequest(
            "canonical persistence retry requires a private recovery".into(),
        ));
    }
    let accepted = match submit_compose_draft(
        &state.config.socket_path,
        candidate.clone(),
        request.expected_revision,
    )
    .await
    {
        Ok(accepted) => accepted,
        Err(error) => {
            let recovery = preserve_compose_snapshot(path, &rendered, &candidate).await;
            if let Err(ref failure) = recovery {
                tracing::warn!(request_id, error = %failure, "could not preserve rejected compose snapshot");
            }
            return Err(error.with_compose_evidence(None, recovery.ok()));
        }
    };
    let committed = async {
        let canonical_content = compose_content_with_accepted_attachments(&rendered, &accepted)?;
        replace_compose_file(path, canonical_content.clone()).await?;
        write_draft_session_metadata(path, &accepted).await?;
        Ok::<_, BridgeError>(canonical_content)
    }
    .await;
    let rendered = match committed {
        Ok(content) => content,
        Err(error) => {
            if let Err(failure) = replace_compose_file(path, content).await {
                tracing::warn!(request_id, error = %failure, "could not restore compose file after persistence failure");
            }
            let recovery = preserve_compose_snapshot(path, &rendered, &accepted).await;
            if let Err(ref failure) = recovery {
                tracing::warn!(request_id, error = %failure, "could not preserve accepted compose snapshot");
            }
            return Err(error.with_compose_evidence(Some(&accepted), recovery.ok()));
        }
    };
    let session = compose_session_from_snapshot(path, &rendered, Some(&accepted))?;
    tracing::debug!(
        request_id,
        endpoint = "compose/update",
        draft_file,
        "bridge compose update completed"
    );
    Ok(Json(json!({ "session": session })))
}

async fn send_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionSendRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    require_canonical_compose(Path::new(&request.draft_path)).await?;
    let request_id = bridge_request_id(&headers);
    let draft_file = Path::new(&request.draft_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("unknown");
    tracing::info!(
        request_id,
        endpoint = "compose/send",
        account_id = %request.account_id,
        draft_file,
        "bridge compose send requested"
    );
    let draft = compose_draft_from_file(
        &request.draft_path,
        &request.account_id,
        None,
        ComposeDraftValidation::Send,
    )
    .await?;
    ensure_compose_revision(&draft, request.expected_revision)?;
    let draft_id = draft.id.clone();
    let mut identity = mxr_core::SendIdentity::for_draft(&draft);
    if let Some(operation_id) = request.operation_id {
        identity.operation_id = operation_id;
    }
    let operation_id = identity.operation_id.clone();
    let message_id = match ipc_request_with_id(
        &state.config.socket_path,
        request_id,
        Request::SendDraft {
            send_identity: Some(identity),
            draft,
            override_safety_token: request.override_safety_token.clone(),
            only_if_held: request.only_if_held,
        },
    )
    .await
    {
        Ok(
            response @ (ResponseData::Ack
            | ResponseData::SendReceipt { .. }
            | ResponseData::SendOutcome { .. }),
        ) => {
            tracing::info!(
                request_id,
                endpoint = "compose/send",
                account_id = %request.account_id,
                draft_file,
                "bridge compose send completed"
            );
            match response {
                ResponseData::SendOutcome {
                    outcome: Some(outcome),
                } if outcome.state == mxr_core::SendOutcomeState::Waiting => {
                    return Ok(Json(json!({
                        "ok": true, "operation_id": operation_id, "state": "waiting",
                        "draft_id": draft_id, "outcome": outcome,
                        "retry_at": outcome.recovery.as_ref().and_then(|status| status.retry_at),
                    })));
                }
                ResponseData::SendReceipt {
                    local_message_id, ..
                } => Some(local_message_id),
                ResponseData::SendOutcome {
                    outcome: Some(outcome),
                } if outcome.state == mxr_core::SendOutcomeState::Accepted => {
                    outcome.local_message_id
                }
                _ => None,
            }
        }
        Ok(_) => return Err(BridgeError::UnexpectedResponse),
        Err(error) => {
            tracing::warn!(
                request_id,
                endpoint = "compose/send",
                account_id = %request.account_id,
                draft_file,
                error_kind = bridge_error_kind(&error),
                "bridge compose send failed"
            );
            return Err(error);
        }
    };
    let cleanup_warnings = cleanup_committed_session(
        Path::new(&request.draft_path),
        SessionCleanup::WithAttachments,
        request_id,
        "compose/send",
    )
    .await;
    Ok(Json(json!({
        "ok": true,
        "operation_id": operation_id,
        "state": "accepted",
        "draft_id": draft_id,
        "message_id": message_id,
        "cleanup_warnings": cleanup_warnings,
    })))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionCleanup {
    WithAttachments,
    /// The stored draft still reads the attachments when it sends.
    KeepAttachments,
}

/// Remove a compose session whose content has already been committed (sent,
/// or stored and scheduled). Failures are logged and returned as warnings,
/// never errors: the commit already happened.
async fn cleanup_committed_session(
    draft_path: &Path,
    cleanup: SessionCleanup,
    request_id: u64,
    endpoint: &'static str,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut note = |what: &str, result: Result<(), BridgeError>| {
        if let Err(error) = result {
            tracing::warn!(
                request_id,
                endpoint,
                stage = what,
                error_kind = bridge_error_kind(&error),
                "compose session cleanup failed after commit"
            );
            warnings.push(format!("Couldn't remove the {what}: {error}"));
        }
    };
    note("session file", remove_compose_file(draft_path).await);
    if cleanup == SessionCleanup::WithAttachments {
        note(
            "attachment folder",
            remove_compose_attachment_dir(draft_path).await,
        );
    }
    note(
        "invite reply sidecar",
        remove_invite_reply_sidecar(draft_path).await,
    );
    warnings
}

/// Run the pre-send safety gate against the current compose session
/// without sending. Mirrors the report `SendDraft` would enforce.
async fn check_compose_session_safety(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionSendRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    require_canonical_compose(Path::new(&request.draft_path)).await?;
    let request_id = bridge_request_id(&headers);
    let draft = compose_draft_from_file(
        &request.draft_path,
        &request.account_id,
        None,
        ComposeDraftValidation::Send,
    )
    .await?;
    ensure_compose_revision(&draft, request.expected_revision)?;
    match ipc_request_with_id(
        &state.config.socket_path,
        request_id,
        Request::CheckDraftSafety {
            draft,
            context: Default::default(),
        },
    )
    .await
    {
        Ok(ResponseData::DraftSafetyReportResponse { report }) => {
            Ok(Json(json!({ "report": report })))
        }
        Ok(_) => Err(BridgeError::UnexpectedResponse),
        Err(error) => Err(error),
    }
}

/// Suggest "maybe include" recipients for the current compose session.
async fn suggest_compose_collaborators(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionSendRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    workspace_owner::require_sidecar(Path::new(&request.draft_path)).await?;
    let request_id = bridge_request_id(&headers);
    let draft = compose_draft_from_file(
        &request.draft_path,
        &request.account_id,
        None,
        ComposeDraftValidation::Send,
    )
    .await?;
    match ipc_request_with_id(
        &state.config.socket_path,
        request_id,
        Request::SuggestCollaborators { draft, limit: 5 },
    )
    .await
    {
        Ok(ResponseData::SuggestedCollaborators { suggestions }) => {
            Ok(Json(json!({ "suggestions": suggestions })))
        }
        Ok(_) => Err(BridgeError::UnexpectedResponse),
        Err(error) => Err(error),
    }
}

async fn save_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionSendRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    require_canonical_compose(Path::new(&request.draft_path)).await?;
    let request_id = bridge_request_id(&headers);
    let draft_file = Path::new(&request.draft_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("unknown");
    let stored_draft_id = request
        .draft_id
        .as_deref()
        .map(parse_draft_id)
        .transpose()?;
    let editing_stored_draft = stored_draft_id.is_some();
    tracing::info!(
        request_id,
        endpoint = "compose/save",
        account_id = %request.account_id,
        draft_file,
        editing_stored_draft,
        "bridge compose save requested"
    );
    let candidate = compose_draft_from_file(
        &request.draft_path,
        &request.account_id,
        stored_draft_id,
        ComposeDraftValidation::Save,
    )
    .await?;
    ensure_compose_revision(&candidate, request.expected_revision)?;
    let draft = persist_compose_draft(
        &state.config.socket_path,
        Path::new(&request.draft_path),
        candidate,
        request.expected_revision,
    )
    .await?;
    let draft_id = draft.id.clone();
    if !request.save_to_server {
        return Ok(Json(
            json!({"ok": true, "draft_id": draft_id, "revision": draft.revision, "draft": draft}),
        ));
    }
    match ipc_request_with_id(
        &state.config.socket_path,
        request_id,
        Request::SaveDraftToServer {
            draft: draft.clone(),
        },
    )
    .await
    {
        Ok(ResponseData::Draft { draft }) => {
            write_draft_session_metadata(Path::new(&request.draft_path), &draft)
                .await
                .map_err(|error| error.with_compose_evidence(Some(&draft), None))?;
            tracing::info!(
                request_id,
                endpoint = "compose/save",
                account_id = %request.account_id,
                draft_file,
                "bridge compose save completed"
            );
            Ok(Json(
                json!({ "ok": true, "draft_id": draft.id, "revision": draft.revision }),
            ))
        }
        Ok(_) => Err(BridgeError::UnexpectedResponse.with_compose_evidence(Some(&draft), None)),
        Err(error) => {
            tracing::warn!(
                request_id,
                endpoint = "compose/save",
                account_id = %request.account_id,
                draft_file,
                error_kind = bridge_error_kind(&error),
                "bridge compose save failed"
            );
            Err(error.with_compose_evidence(Some(&draft), None))
        }
    }
}

/// Store the compose session as a local draft and schedule it, in one call.
///
/// Parses the session file exactly like `compose/session/send` and
/// `compose/session/save` do, so reply headers (In-Reply-To, References,
/// thread id), the From alias, attachments and an invite reply all carry into
/// the stored draft. Nothing is pushed to the provider. A session restored
/// from a stored draft (`draft_id`) updates that draft in place instead of
/// storing a copy.
///
/// Persistence records the accepted revision before scheduling, so a failed
/// schedule leaves the session able to edit or retry the same stored draft.
async fn schedule_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionScheduleRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    require_canonical_compose(Path::new(&request.draft_path)).await?;
    let request_id = bridge_request_id(&headers);
    let draft_file = Path::new(&request.draft_path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("unknown");
    let stored_draft_id = request
        .draft_id
        .as_deref()
        .map(parse_draft_id)
        .transpose()?;
    let editing_stored_draft = stored_draft_id.is_some();
    tracing::info!(
        request_id,
        endpoint = "compose/schedule",
        account_id = %request.account_id,
        draft_file,
        editing_stored_draft,
        "bridge compose schedule requested"
    );
    let candidate = compose_draft_from_file(
        &request.draft_path,
        &request.account_id,
        stored_draft_id,
        ComposeDraftValidation::Send,
    )
    .await?;
    ensure_compose_revision(&candidate, request.expected_revision)?;
    let draft = persist_compose_draft(
        &state.config.socket_path,
        Path::new(&request.draft_path),
        candidate,
        request.expected_revision,
    )
    .await?;
    let draft_id = draft.id.clone();
    let stored = async {
        match ipc_request_with_id(
            &state.config.socket_path,
            request_id,
            Request::ScheduleSend {
                managed_attachments_reviewed: true,
                expected_revision: draft.revision,
                draft_id: draft_id.clone(),
                send_at: request.send_at,
                undo_window: false,
            },
        )
        .await?
        {
            ResponseData::Ack => Ok(()),
            _ => Err(BridgeError::UnexpectedResponse),
        }
    }
    .await;
    if let Err(error) = stored {
        tracing::warn!(
            request_id,
            endpoint = "compose/schedule",
            account_id = %request.account_id,
            draft_file,
            error_kind = bridge_error_kind(&error),
            "bridge compose schedule failed"
        );
        return Err(error.with_compose_evidence(Some(&draft), None));
    }
    let cleanup_warnings = cleanup_committed_session(
        Path::new(&request.draft_path),
        SessionCleanup::KeepAttachments,
        request_id,
        "compose/schedule",
    )
    .await;
    tracing::info!(
        request_id,
        endpoint = "compose/schedule",
        account_id = %request.account_id,
        draft_file,
        "bridge compose schedule completed"
    );
    Ok(Json(json!({
        "ok": true,
        "draft_id": draft_id,
        "send_at": request.send_at,
        "cleanup_warnings": cleanup_warnings,
    })))
}

async fn upload_compose_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionAttachmentRequest>,
) -> Result<Json<request_types::ComposeAttachmentResponse>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    let mut connection =
        remote_browser::connect(&state.config.socket_path, mxr_protocol::ClientKind::Web)
            .await
            .map_err(map_bridge_error)?;
    connection
        .require_draft_attachment_upload()
        .await
        .map_err(map_bridge_error)?;
    require_canonical_compose(Path::new(&request.draft_path)).await?;
    let mut owner = compose_draft_from_file(
        &request.draft_path,
        &request.account_id,
        None,
        ComposeDraftValidation::Incomplete,
    )
    .await?;
    match request.operation.as_str() {
        "begin" => {
            let metadata = request
                .metadata
                .ok_or_else(|| BridgeError::BadRequest("upload declaration required".into()))?;
            if metadata.draft_id != owner.id || metadata.account_id != owner.account_id {
                return Err(BridgeError::BadRequest(
                    "upload owner does not match compose session".into(),
                ));
            }
            ipc_request(
                &state.config.socket_path,
                Request::PreviewDraftAttachment {
                    metadata: metadata.clone(),
                },
            )
            .await?;
            if owner.revision.is_none() {
                owner = persist_compose_draft(
                    &state.config.socket_path,
                    Path::new(&request.draft_path),
                    owner,
                    None,
                )
                .await?;
            }
            ipc_request(
                &state.config.socket_path,
                Request::BeginDraftAttachment { metadata },
            )
            .await?;
            Ok(Json(request_types::ComposeAttachmentResponse::Begin(
                request_types::ComposeAttachmentOwnerResponse {
                    draft_id: owner.id,
                    revision: owner.revision.ok_or(BridgeError::UnexpectedResponse)?,
                },
            )))
        }
        "chunk" => {
            ipc_request(
                &state.config.socket_path,
                Request::WriteDraftAttachmentChunk {
                    draft_id: owner.id,
                    account_id: owner.account_id,
                    resource_id: request
                        .resource_id
                        .ok_or_else(|| BridgeError::BadRequest("resource ID required".into()))?,
                    offset: request
                        .offset
                        .ok_or_else(|| BridgeError::BadRequest("chunk offset required".into()))?,
                    data_base64: request
                        .content_base64
                        .ok_or_else(|| BridgeError::BadRequest("chunk bytes required".into()))?,
                },
            )
            .await?;
            Ok(Json(request_types::ComposeAttachmentResponse::Chunk(
                request_types::ComposeAttachmentChunkResponse { ok: true },
            )))
        }
        "finalize" => {
            let metadata = match ipc_request(
                &state.config.socket_path,
                Request::FinalizeDraftAttachment {
                    draft_id: owner.id.clone(),
                    account_id: owner.account_id.clone(),
                    resource_id: request
                        .resource_id
                        .ok_or_else(|| BridgeError::BadRequest("resource ID required".into()))?,
                },
            )
            .await?
            {
                ResponseData::DraftAttachment { metadata } => metadata,
                _ => return Err(BridgeError::UnexpectedResponse),
            };
            let mut canonical = match ipc_request(
                &state.config.socket_path,
                Request::GetDraft {
                    draft_id: owner.id.clone(),
                },
            )
            .await?
            {
                ResponseData::Draft { draft } => draft,
                _ => return Err(BridgeError::UnexpectedResponse),
            };
            ensure_compose_revision(&canonical, request.expected_revision)?;
            let set = canonical.managed_attachments.get_or_insert_default();
            if !set.iter().any(|resource| resource.id == metadata.id) {
                set.push(metadata.clone());
            }
            canonical = match ipc_request(
                &state.config.socket_path,
                Request::UpdateDraft { draft: canonical },
            )
            .await?
            {
                ResponseData::Draft { draft } => draft,
                _ => return Err(BridgeError::UnexpectedResponse),
            };
            let resource_reference = format!("mxr-resource:{}/{}", metadata.id, metadata.filename);
            let raw = read_compose_file(Path::new(&request.draft_path)).await?;
            let (mut frontmatter, body) = parse_compose_content(&raw)?;
            if !frontmatter.attach.contains(&resource_reference) {
                frontmatter.attach.push(resource_reference);
            }
            let context = if frontmatter.forward_source.is_some() {
                None
            } else {
                extract_compose_context(&raw)
            };
            let rendered = render_compose_file(&frontmatter, &body, context.as_deref())
                .map_err(|error| BridgeError::Ipc(error.to_string()))?;
            replace_compose_file(Path::new(&request.draft_path), rendered).await?;
            write_draft_session_metadata(Path::new(&request.draft_path), &canonical).await?;
            Ok(Json(request_types::ComposeAttachmentResponse::Finalize(
                request_types::ComposeAttachmentUploadResponse {
                    path: format!("mxr-resource:{}/{}", metadata.id, metadata.filename),
                    filename: metadata.filename,
                    size_bytes: metadata.length_bytes,
                    draft_id: canonical.id,
                    revision: canonical.revision.ok_or(BridgeError::UnexpectedResponse)?,
                },
            )))
        }
        _ => Err(BridgeError::BadRequest(
            "upload operation must be begin, chunk or finalize".into(),
        )),
    }
}

async fn discard_compose_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ComposeSessionPathRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _compose_guard = state
        .lock_compose_file(Path::new(&request.draft_path))
        .await?;
    workspace_owner::require_sidecar(Path::new(&request.draft_path)).await?;
    if let Some(draft) = read_draft_session_metadata(Path::new(&request.draft_path)).await? {
        if draft.revision.is_some()
            && compose_recovery_source(Path::new(&request.draft_path))
                .await?
                .is_none()
        {
            let deleted = ipc_request(
                &state.config.socket_path,
                Request::DeleteDraft {
                    draft_id: draft.id,
                    expected_revision: request.expected_revision,
                },
            )
            .await;
            match deleted {
                Err(BridgeError::RemoteTarget { code, .. })
                    if matches!(code.as_str(), "draft_not_found" | "draft_sent") => {}
                answer => drop(answer?),
            }
        }
    }
    remove_compose_file(Path::new(&request.draft_path)).await?;
    remove_compose_attachment_dir(Path::new(&request.draft_path)).await?;
    remove_invite_reply_sidecar(Path::new(&request.draft_path)).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct SnoozePresetsQuery {
    #[serde(default)]
    token: Option<String>,
    /// The browser's IANA zone; see `Request::ResolveTime::time_zone`.
    #[serde(default)]
    time_zone: Option<String>,
}

/// Presets resolved by the daemon's `ResolveTime`, in the browser's zone,
/// so the time a preset shows is the time the web app stores. A preset that
/// has passed (tonight, after the evening hour) is left out. Two presets can
/// name the same day (Monday and in 3 days, on a Friday): a caller may ask for
/// either by its id.
async fn snooze_presets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SnoozePresetsQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    let socket_path = &state.config.socket_path;
    let presets = [
        ("tomorrow", "Tomorrow morning"),
        ("tonight", "Tonight"),
        ("weekend", "Weekend"),
        ("monday", "Next Monday"),
    ];
    let answers = futures::future::try_join_all(presets.iter().map(|(name, _)| {
        ipc_request(
            socket_path,
            Request::ResolveTime {
                input: (*name).to_string(),
                now: None,
                time_zone: query.time_zone.clone(),
            },
        )
    }))
    .await?;
    let tomorrow = answers.iter().find_map(|answer| match answer {
        ResponseData::ResolvedTime {
            resolution: Some(resolution),
            ..
        } => DateTime::parse_from_rfc3339(&resolution.choices.first()?.local).ok(),
        _ => None,
    });
    let in_three_days = match tomorrow {
        Some(tomorrow) => Some(
            ipc_request(
                socket_path,
                Request::ResolveTime {
                    input: (tomorrow.date_naive() + chrono::Duration::days(2)).to_string(),
                    now: None,
                    time_zone: query.time_zone.clone(),
                },
            )
            .await?,
        ),
        None => None,
    };
    let presets = presets
        .into_iter()
        .zip(answers)
        .chain(in_three_days.map(|answer| (("in_3_days", "In 3 days"), answer)))
        .filter_map(|((name, label), answer)| match answer {
            ResponseData::ResolvedTime {
                resolution: Some(resolution),
                ..
            } => Some(json!({
                "id": name,
                "name": name,
                "label": label,
                "wakeAt": resolution.at,
                "description": resolution.description,
            })),
            _ => None,
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({ "presets": presets })))
}

async fn snooze(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<SnoozeRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let config = load_config().unwrap_or_default().snooze;
    let wake_at = resolve_snooze_until(&request.until, &config)?;
    let _ = ack_request(
        &state.config.socket_path,
        Request::Snooze {
            message_id: parse_message_id(&request.message_id)?,
            wake_at,
        },
    )
    .await?;
    Ok(Json(json!({ "ok": true, "wake_at": wake_at })))
}

async fn unsubscribe(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<UnsubscribeRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::Unsubscribe {
            message_id: parse_message_id(&request.message_id)?,
        },
    )
    .await?
    {
        ResponseData::Ack => Ok(Json(json!({ "ok": true }))),
        ResponseData::UnsubscribePage { url } => Ok(Json(json!({ "ok": true, "open_url": url }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn unsubscribe_purge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<UnsubscribePurgeRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = request
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::UnsubscribePurge {
            address: request.address,
            account_id,
            dry_run: request.dry_run,
            archive_on_no_method: request.archive_on_no_method,
            preview_token: request.preview_token,
        },
    )
    .await?
    {
        ResponseData::UnsubscribePurgeResult { result } => Ok(Json(json!({
            "ok": !matches!(
                result.status,
                mxr_protocol::UnsubscribePurgeStatusData::Failed
                    | mxr_protocol::UnsubscribePurgeStatusData::NoMethod
            ),
            "result": result,
        }))),
        other => Ok(Json(
            json!({ "ok": false, "unexpected": format!("{other:?}") }),
        )),
    }
}

async fn commit_unsubscribe_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<CommitUnsubscribePreviewRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = request
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::CommitUnsubscribePreview {
            address: request.address,
            account_id,
            preview_token: request.preview_token,
            archive: request.archive,
            archive_on_no_method: request.archive_on_no_method,
        },
    )
    .await?
    {
        ResponseData::UnsubscribePurgeResult { result } => Ok(Json(json!({
            "ok": !matches!(result.status, mxr_protocol::UnsubscribePurgeStatusData::Failed | mxr_protocol::UnsubscribePurgeStatusData::NoMethod),
            "result": result,
        }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn reply_to_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<InviteReplyRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let message_id = parse_message_id(&request.message_id)?;
    match ipc_request(
        &state.config.socket_path,
        Request::RespondInvite {
            message_id,
            action: request.action,
            dry_run: request.dry_run,
        },
    )
    .await?
    {
        ResponseData::InviteResponsePreview { preview } => Ok(Json(json!({
            "status": "preview",
            "preview": preview,
        }))),
        ResponseData::InviteResponseSent { result } => Ok(Json(json!({
            "status": "sent",
            "result": result,
        }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn open_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<AttachmentRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::OpenAttachment {
            message_id: parse_message_id(&request.message_id)?,
            attachment_id: parse_attachment_id(&request.attachment_id)?,
        },
    )
    .await?
    {
        ResponseData::AttachmentFile { file } => Ok(Json(json!({ "file": file }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn download_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<AttachmentRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::DownloadAttachment {
            message_id: parse_message_id(&request.message_id)?,
            attachment_id: parse_attachment_id(&request.attachment_id)?,
            destination: None,
        },
    )
    .await?
    {
        ResponseData::AttachmentFile { file } => Ok(Json(json!({ "file": file }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

fn cached_json_response<T: Serialize>(
    request_headers: Option<&HeaderMap>,
    value: &T,
) -> Result<Response, BridgeError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|err| BridgeError::Ipc(format!("response serialize: {err}")))?;
    let etag = inline_images::strong_etag(&bytes);
    if request_headers.is_some_and(|headers| inline_images::if_none_match_matches(headers, &etag)) {
        return axum::response::Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(axum::http::header::ETAG, etag)
            .header(
                axum::http::header::CACHE_CONTROL,
                inline_images::IMMUTABLE_CACHE_CONTROL,
            )
            .header(axum::http::header::VARY, inline_images::AUTH_VARY)
            .body(axum::body::Body::empty())
            .map_err(|err| BridgeError::Ipc(err.to_string()));
    }
    axum::response::Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .header(axum::http::header::ETAG, etag)
        .header(
            axum::http::header::CACHE_CONTROL,
            inline_images::IMMUTABLE_CACHE_CONTROL,
        )
        .header(axum::http::header::VARY, inline_images::AUTH_VARY)
        .body(axum::body::Body::from(bytes))
        .map_err(|err| BridgeError::Ipc(err.to_string()))
}

async fn attachment_transfer_metadata(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<AttachmentRequest>,
) -> Result<Response, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::GetAttachmentTransferMetadata {
            message_id: parse_message_id(&request.message_id)?,
            attachment_id: parse_attachment_id(&request.attachment_id)?,
        },
    )
    .await?
    {
        ResponseData::AttachmentTransferMetadata { metadata } => {
            cached_json_response(None, &metadata)
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn attachment_transfer_chunk(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<AttachmentChunkRequest>,
) -> Result<Response, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ReadAttachmentChunk {
            message_id: parse_message_id(&request.message_id)?,
            attachment_id: parse_attachment_id(&request.attachment_id)?,
            offset: request.offset,
            length: request.length,
        },
    )
    .await?
    {
        ResponseData::AttachmentChunk { chunk } => cached_json_response(None, &chunk),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn attachment_transfer_chunk_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AttachmentChunkQuery>,
) -> Result<Response, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ReadAttachmentChunk {
            message_id: parse_message_id(&query.message_id)?,
            attachment_id: parse_attachment_id(&query.attachment_id)?,
            offset: query.offset,
            length: query.length,
        },
    )
    .await?
    {
        ResponseData::AttachmentChunk { chunk } => cached_json_response(Some(&headers), &chunk),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn rules(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(&state.config.socket_path, Request::ListRules).await? {
        ResponseData::Rules { rules } => Ok(Json(json!({ "rules": rules }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn rule_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RuleQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::GetRule {
            rule: query.rule.clone(),
        },
    )
    .await?
    {
        ResponseData::RuleData { rule } => Ok(Json(json!({ "rule": rule }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn rule_form(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RuleQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::GetRuleForm {
            rule: query.rule.clone(),
        },
    )
    .await?
    {
        ResponseData::RuleFormData { form } => Ok(Json(json!({ "form": form }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn rule_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RuleQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ListRuleHistory {
            rule: Some(query.rule.clone()),
            limit: 20,
        },
    )
    .await?
    {
        ResponseData::RuleHistory { entries } => Ok(Json(json!({ "entries": entries }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn rule_dry_run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RuleQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::DryRunRules {
            rule: Some(query.rule.clone()),
            all: false,
            after: None,
        },
    )
    .await?
    {
        ResponseData::RuleDryRun { results } => Ok(Json(json!({ "results": results }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn upsert_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<UpsertRuleRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::UpsertRule { rule: request.rule },
    )
    .await?
    {
        ResponseData::RuleData { rule } => Ok(Json(json!({ "rule": rule }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn upsert_rule_form(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<UpsertRuleFormRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::UpsertRuleForm {
            account_id: request.account_id,
            existing_rule: request.existing_rule,
            name: request.name,
            condition: request.condition,
            action: request.action,
            priority: request.priority,
            enabled: request.enabled,
        },
    )
    .await?
    {
        ResponseData::RuleData { rule } => Ok(Json(json!({ "rule": rule }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn delete_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<DeleteRuleRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let _ = ack_request(
        &state.config.socket_path,
        Request::DeleteRule { rule: request.rule },
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn accounts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(&state.config.socket_path, Request::ListAccounts).await? {
        ResponseData::Accounts { accounts } => Ok(Json(json!({ "accounts": accounts }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn test_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(account): Json<mxr_protocol::AccountConfigData>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let request_id = bridge_request_id(&headers);
    tracing::info!(
        request_id,
        endpoint = "accounts/test",
        account_key = %account.key,
        sync_kind = account_sync_kind(&account),
        send_kind = account_send_kind(&account),
        has_inline_imap_password = account_has_inline_imap_password(&account),
        has_inline_smtp_password = account_has_inline_smtp_password(&account),
        "bridge account test requested"
    );

    match ipc_request_with_id(
        &state.config.socket_path,
        request_id,
        Request::TestAccountConfig {
            account: account.clone(),
        },
    )
    .await
    {
        Ok(ResponseData::AccountOperation { result }) => {
            tracing::info!(
                request_id,
                endpoint = "accounts/test",
                account_key = %account.key,
                ok = result.ok,
                save_ok = result.save.as_ref().map(|step| step.ok),
                auth_ok = result.auth.as_ref().map(|step| step.ok),
                sync_ok = result.sync.as_ref().map(|step| step.ok),
                send_ok = result.send.as_ref().map(|step| step.ok),
                "bridge account test completed"
            );
            Ok(Json(json!({ "result": result })))
        }
        Ok(_) => Err(BridgeError::UnexpectedResponse),
        Err(error) => {
            tracing::warn!(
                request_id,
                endpoint = "accounts/test",
                account_key = %account.key,
                error_kind = bridge_error_kind(&error),
                "bridge account test failed"
            );
            Err(error)
        }
    }
}

async fn discover_account_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<DiscoverAccountRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request_with_id(
        &state.config.socket_path,
        bridge_request_id(&headers),
        Request::DiscoverAccountSettings {
            email: request.email,
        },
    )
    .await?
    {
        ResponseData::AccountDiscovery { discovery } => Ok(Json(json!({ "discovery": discovery }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn companion_apps(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    companion_apps_response(&state, &headers, Request::ListCompanionApps).await
}

async fn install_companion_app(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<InstallCompanionAppRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let install = Request::InstallCompanionApp { app: request.app };
    companion_apps_response(&state, &headers, install).await
}

async fn companion_apps_response(
    state: &AppState,
    headers: &HeaderMap,
    request: Request,
) -> Result<Json<serde_json::Value>, BridgeError> {
    match ipc_request_with_id(
        &state.config.socket_path,
        bridge_request_id(headers),
        request,
    )
    .await?
    {
        ResponseData::CompanionApps { computer, apps } => {
            Ok(Json(json!({ "computer": computer, "apps": apps })))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn upsert_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(account): Json<mxr_protocol::AccountConfigData>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let request_id = bridge_request_id(&headers);
    tracing::info!(
        request_id,
        endpoint = "accounts/upsert",
        account_key = %account.key,
        sync_kind = account_sync_kind(&account),
        send_kind = account_send_kind(&account),
        has_inline_imap_password = account_has_inline_imap_password(&account),
        has_inline_smtp_password = account_has_inline_smtp_password(&account),
        "bridge account upsert requested"
    );
    match run_account_save_workflow(request_id, &state.config.socket_path, account.clone()).await {
        Ok(result) => {
            tracing::info!(
                request_id,
                endpoint = "accounts/upsert",
                account_key = %account.key,
                ok = result.ok,
                save_ok = result.save.as_ref().map(|step| step.ok),
                auth_ok = result.auth.as_ref().map(|step| step.ok),
                sync_ok = result.sync.as_ref().map(|step| step.ok),
                send_ok = result.send.as_ref().map(|step| step.ok),
                "bridge account upsert completed"
            );
            Ok(Json(json!({ "result": result })))
        }
        Err(error) => {
            tracing::warn!(
                request_id,
                endpoint = "accounts/upsert",
                account_key = %account.key,
                error_kind = bridge_error_kind(&error),
                "bridge account upsert failed"
            );
            Err(error)
        }
    }
}

async fn set_default_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<SetDefaultAccountRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::SetDefaultAccount { key: request.key },
    )
    .await?
    {
        ResponseData::AccountOperation { result } => Ok(Json(json!({ "result": result }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn start_auth_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<StartAuthSessionRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let request_id = bridge_request_id(&headers);
    match ipc_request_with_id(
        &state.config.socket_path,
        request_id,
        Request::StartAuthSession {
            account: request.account,
            reauthorize: request.reauthorize,
            flow: request.flow,
            redirect_port: request.redirect_port,
        },
    )
    .await?
    {
        ResponseData::AuthSession { session } => Ok(Json(json!({ "session": session }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn get_auth_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(session_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::GetAuthSession {
            session_id: mxr_protocol::AuthSessionId(session_id),
        },
    )
    .await?
    {
        ResponseData::AuthSession { session } => Ok(Json(json!({ "session": session }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn cancel_auth_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(session_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::CancelAuthSession {
            session_id: mxr_protocol::AuthSessionId(session_id),
        },
    )
    .await?
    {
        ResponseData::AuthSession { session } => Ok(Json(json!({ "session": session }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn complete_auth_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(session_id): AxumPath<String>,
    Json(request): Json<CompleteAuthSessionRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::CompleteAuthSession {
            session_id: mxr_protocol::AuthSessionId(session_id),
            save_account: request.save_account,
            authorization: request.authorization,
        },
    )
    .await?
    {
        ResponseData::AuthSession { session } => Ok(Json(json!({ "session": session }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn archive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<MessageIdsRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::Archive {
            message_ids: parse_message_ids(&request.message_ids)?,
        },
    )
    .await
}

async fn trash(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<MessageIdsRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::Trash {
            message_ids: parse_message_ids(&request.message_ids)?,
        },
    )
    .await
}

async fn spam(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<MessageIdsRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::Spam {
            message_ids: parse_message_ids(&request.message_ids)?,
        },
    )
    .await
}

async fn star(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<StarRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::Star {
            message_ids: parse_message_ids(&request.message_ids)?,
            starred: request.starred,
        },
    )
    .await
}

async fn mark_read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ReadRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::SetRead {
            message_ids: parse_message_ids(&request.message_ids)?,
            read: request.read,
        },
    )
    .await
}

async fn mark_read_and_archive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<MessageIdsRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::ReadAndArchive {
            message_ids: parse_message_ids(&request.message_ids)?,
        },
    )
    .await
}

async fn modify_labels(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<ModifyLabelsRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::ModifyLabels {
            message_ids: parse_message_ids(&request.message_ids)?,
            add: request.add,
            remove: request.remove,
        },
    )
    .await
}

async fn move_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<MoveRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::Move {
            message_ids: parse_message_ids(&request.message_ids)?,
            target_label: request.target_label,
        },
    )
    .await
}

async fn route_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<RouteRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_mutation(
        &state.config.socket_path,
        mxr_protocol::MutationCommand::Route {
            message_ids: parse_message_ids(&request.message_ids)?,
            to_label: request.to_label,
            from_queue_label: request.from_queue_label,
            archive: request.archive,
            dry_run: request.dry_run,
        },
    )
    .await
}

async fn events(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> impl IntoResponse {
    if let Err(error) = ensure_authorized_with_query_token(
        &headers,
        auth.token.as_deref(),
        &state.config.auth_token,
    ) {
        return error.into_response();
    }
    // If the client offered the `bearer` subprotocol (browser auth path),
    // accept it so the WS handshake completes with a negotiated
    // subprotocol — RFC 6455 requires that any offered subprotocol be
    // explicitly accepted or the client may abort.
    let ws = if headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|p| p.trim() == "bearer"))
    {
        ws.protocols(["bearer"])
    } else {
        ws
    };
    let proof = remote_browser::proof();
    ws.on_upgrade(move |socket| remote_browser::events(socket, state.config.socket_path, proof))
}

async fn ipc_request(socket_path: &Path, request: Request) -> Result<ResponseData, BridgeError> {
    if remote_browser::proof().is_some() && matches!(request, Request::GetStatus) {
        return remote_browser::status(socket_path).await;
    }
    ipc_request_with_id(socket_path, next_bridge_request_id(), request).await
}

async fn ipc_request_with_id(
    socket_path: &Path,
    request_id: u64,
    request: Request,
) -> Result<ResponseData, BridgeError> {
    let mut connection = remote_browser::connect(socket_path, mxr_protocol::ClientKind::Web)
        .await
        .map_err(map_bridge_error)?
        .with_start_id(request_id);
    let owner = workspace_owner::captured();
    connection
        .request_response_owned(request, owner.as_ref(), |_| {}, None)
        .await
        .and_then(|response| match response {
            mxr_protocol::Response::Ok { data } => Ok(data),
            mxr_protocol::Response::Error {
                message,
                kind,
                code,
                retryable,
                details,
            } => Err(ClientError::Daemon {
                message,
                kind,
                code,
                retryable,
                details,
            }),
        })
        .map_err(map_bridge_error)
}

/// Per-mailbox counts over the accounts in scope, or `None` when the daemon
/// does not provide them (callers use the labels' own counts). The bridge
/// opens a connection per request, and the shared client helper reconnects
/// after an older daemon refuses the request, so nothing is left poisoned.
async fn system_mailbox_counts_request(
    socket_path: &Path,
    account_id: Option<AccountId>,
) -> Result<Option<Vec<mxr_protocol::SystemMailboxCount>>, BridgeError> {
    let connect = || async {
        remote_browser::connect(socket_path, mxr_protocol::ClientKind::Web)
            .await
            .map(|connection| connection.with_start_id(next_bridge_request_id()))
    };
    let mut connection = connect().await.map_err(map_bridge_error)?;
    connection
        .system_mailbox_counts(account_id, connect)
        .await
        .map_err(map_bridge_error)
}

/// Map a `mxr-sdk` failure onto the bridge's HTTP error vocabulary,
/// preserving the exact strings the bridge produced before (connect failures
/// carry the raw io-error text `bridge_error_is_missing_file` inspects; a clean
/// close stays "connection closed").
fn map_bridge_error(error: ClientError) -> BridgeError {
    remote_browser::observe_client_error(&error);
    match error {
        ClientError::Connect { source, .. } => BridgeError::Connect(source.to_string()),
        ClientError::Daemon {
            message,
            code,
            details,
            ..
        } if code == "draft_revision_conflict" => BridgeError::DraftConflict { message, details },
        ClientError::Daemon {
            message,
            code,
            details,
            ..
        } if code == "remote_grant_required" || code == "remote_admin_refused" => {
            BridgeError::Forbidden {
                message,
                code,
                details,
            }
        }
        ClientError::Daemon { message, code, .. }
            if matches!(
                code.as_str(),
                "remote_target_not_found"
                    | "remote_request_expired"
                    | "remote_request_conflict"
                    | "draft_not_found"
                    | "draft_sent"
                    | "send_not_scheduled"
                    | "conflict"
            ) =>
        {
            let status = match code.as_str() {
                "remote_target_not_found"
                | "draft_not_found"
                | "draft_sent"
                | "send_not_scheduled" => StatusCode::NOT_FOUND,
                "remote_request_expired" => StatusCode::GONE,
                _ => StatusCode::CONFLICT,
            };
            BridgeError::RemoteTarget {
                status,
                message,
                code,
            }
        }
        ClientError::Daemon {
            message,
            kind,
            code,
            details,
            ..
        } if code.starts_with("archive_") || code.starts_with("workspace_") => {
            BridgeError::ArchiveConflict {
                message,
                kind,
                code,
                details,
            }
        }
        ClientError::Daemon { message, kind, .. } => BridgeError::Daemon { message, kind },
        ClientError::Closed => BridgeError::Ipc("connection closed".into()),
        ClientError::Io(source) => BridgeError::Ipc(source.to_string()),
        ClientError::DaemonIncompatible { message } => BridgeError::Ipc(message),
        error @ ClientError::SelectionChanged => BridgeError::Ipc(error.to_string()),
        ClientError::UnexpectedFrame {
            is_response: false, ..
        } => BridgeError::UnexpectedResponse,
        ClientError::UnexpectedFrame {
            frame_id,
            expected_id,
            ..
        } => BridgeError::Ipc(format!(
            "unexpected response id {frame_id} while awaiting {expected_id}"
        )),
        ClientError::Timeout(duration) => BridgeError::Timeout(format!(
            "IPC request timed out after {} seconds",
            duration.as_secs()
        )),
        ClientError::Transport(error) => BridgeError::Connect(error.to_string()),
    }
}

async fn bridge_events(mut socket: WebSocket, socket_path: PathBuf) {
    let mut connection =
        match remote_browser::connect(&socket_path, mxr_protocol::ClientKind::Web).await {
            Ok(connection) => connection,
            Err(error) => {
                let detail = match error {
                    ClientError::Connect { source, .. } => source.to_string(),
                    other => other.to_string(),
                };
                let _ = socket
                    .send(WebSocketMessage::Text(
                        serde_json::json!({ "error": detail }).to_string().into(),
                    ))
                    .await;
                return;
            }
        };

    let mut auth_check = tokio::time::interval(std::time::Duration::from_secs(2));
    loop {
        tokio::select! {
            _ = auth_check.tick(), if remote_browser::proof().is_some() => {
                if !remote_browser::validate_current().await { break; }
            }
            event = connection.next_event() => {
                let Ok(message) = event else {
                    break;
                };
                let IpcPayload::Event(event) = message.payload else {
                    continue;
                };
                if remote_browser::session_id().is_some_and(|parent| !remote_browser::event_visible(&parent, &event)) { continue; }
                if !matches!(event, mxr_protocol::DaemonEvent::ServerStopping { .. }) && !remote_browser::validate_current().await { break; }
                let event = if remote_browser::proof().is_some() { remote_browser::public_event(event) } else { event };
                let Ok(payload) = serde_json::to_string(&event) else {
                    break;
                };
                if socket
                    .send(WebSocketMessage::Text(payload.into()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            frame = socket.recv() => match frame {
                None | Some(Err(_) | Ok(WebSocketMessage::Close(_))) => break,
                Some(Ok(WebSocketMessage::Text(text))) if is_app_ping(&text) => {
                    let pong = json!({ "type": "pong" }).to_string();
                    if socket
                        .send(WebSocketMessage::Text(pong.into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                // Protocol-level pings are answered by axum; other client
                // frames carry nothing the bridge acts on.
                Some(Ok(_)) => {}
            },
        }
    }
}

/// Application-level keepalive: browsers cannot send WebSocket ping frames,
/// so the SPA may send `{"type":"ping"}` and expect `{"type":"pong"}`.
fn is_app_ping(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .is_ok_and(|value| value.get("type").and_then(serde_json::Value::as_str) == Some("ping"))
}

fn parse_thread_id(value: &str) -> Result<ThreadId, BridgeError> {
    Uuid::parse_str(value)
        .map(ThreadId::from_uuid)
        .map_err(|_| BridgeError::BadRequest(format!("invalid thread id: {value}")))
}

fn parse_message_id(value: &str) -> Result<MessageId, BridgeError> {
    Uuid::parse_str(value)
        .map(MessageId::from_uuid)
        .map_err(|_| BridgeError::BadRequest(format!("invalid message id: {value}")))
}

fn parse_draft_id(value: &str) -> Result<DraftId, BridgeError> {
    Uuid::parse_str(value)
        .map(DraftId::from_uuid)
        .map_err(|_| BridgeError::BadRequest(format!("invalid draft id: {value}")))
}

fn parse_attachment_id(value: &str) -> Result<mxr_core::AttachmentId, BridgeError> {
    Uuid::parse_str(value)
        .map(mxr_core::AttachmentId::from_uuid)
        .map_err(|_| BridgeError::BadRequest(format!("invalid attachment id: {value}")))
}

fn parse_message_ids(values: &[String]) -> Result<Vec<MessageId>, BridgeError> {
    values
        .iter()
        .map(|value| parse_message_id(value))
        .collect::<Result<Vec<_>, _>>()
}

fn parse_account_id(value: &str) -> Result<AccountId, BridgeError> {
    Uuid::parse_str(value)
        .map(AccountId::from_uuid)
        .map_err(|_| BridgeError::BadRequest(format!("invalid account id: {value}")))
}

fn parse_label_id(value: &str) -> Result<LabelId, BridgeError> {
    Uuid::parse_str(value)
        .map(LabelId::from_uuid)
        .map_err(|_| BridgeError::BadRequest(format!("invalid label id: {value}")))
}

async fn create_compose_session(
    socket_path: &Path,
    request: ComposeSessionStartRequest,
) -> Result<serde_json::Value, BridgeError> {
    let (account_id, from) = default_account(socket_path).await?;
    let mut invite_reply: Option<mxr_core::types::InlineCalendarReply> = None;
    let (kind, account_id, cursor_line, from_seed) = match request.kind {
        ComposeSessionKindRequest::New => (
            ComposeKind::New {
                to: request.to.unwrap_or_default(),
                subject: String::new(),
            },
            account_id,
            None::<usize>,
            from,
        ),
        ComposeSessionKindRequest::Reply | ComposeSessionKindRequest::ReplyAll => {
            let message_id = request.message_id.as_deref().ok_or_else(|| {
                BridgeError::BadRequest("compose reply missing message_id".into())
            })?;
            let envelope = envelope_for_message(socket_path, message_id).await?;
            let response = ipc_request(
                socket_path,
                Request::PrepareReply {
                    message_id: envelope.id.clone(),
                    reply_all: matches!(request.kind, ComposeSessionKindRequest::ReplyAll),
                },
            )
            .await?;
            let context = match response {
                ResponseData::ReplyContext { context } => context,
                _ => return Err(BridgeError::UnexpectedResponse),
            };
            let from_seed = context.from.clone();
            (
                ComposeKind::Reply {
                    reply_all: matches!(request.kind, ComposeSessionKindRequest::ReplyAll),
                    in_reply_to: context.in_reply_to,
                    references: context.references,
                    thread_id: context.thread_id,
                    to: context.reply_to,
                    cc: context.cc,
                    subject: context.subject,
                    thread_context: context.thread_context,
                },
                envelope.account_id,
                None,
                from_seed,
            )
        }
        ComposeSessionKindRequest::Forward => {
            let message_id = request.message_id.as_deref().ok_or_else(|| {
                BridgeError::BadRequest("compose forward missing message_id".into())
            })?;
            let envelope = envelope_for_message(socket_path, message_id).await?;
            let response = ipc_request(
                socket_path,
                Request::PrepareForward {
                    message_id: envelope.id.clone(),
                },
            )
            .await?;
            let context = match response {
                ResponseData::ForwardContext { context } => context,
                _ => return Err(BridgeError::UnexpectedResponse),
            };
            let from_seed = context.from.clone();
            (
                ComposeKind::Forward {
                    subject: context.subject,
                    original_context: context.forwarded_content,
                    source: Some(context.source.ok_or_else(|| BridgeError::BadRequest("Daemon cannot prepare complete forwards; upgrade and restart the daemon".into()))?),
                },
                envelope.account_id,
                None,
                from_seed,
            )
        }
        ComposeSessionKindRequest::InviteReply => {
            let message_id = request.message_id.as_deref().ok_or_else(|| {
                BridgeError::BadRequest("compose invite_reply missing message_id".into())
            })?;
            let action_str = request.action.as_deref().ok_or_else(|| {
                BridgeError::BadRequest("compose invite_reply missing action".into())
            })?;
            let action = match action_str.to_ascii_lowercase().as_str() {
                "accept" => mxr_protocol::CalendarInviteActionData::Accept,
                "tentative" | "maybe" => mxr_protocol::CalendarInviteActionData::Tentative,
                "decline" => mxr_protocol::CalendarInviteActionData::Decline,
                other => {
                    return Err(BridgeError::BadRequest(format!(
                        "invalid invite action: {other}"
                    )))
                }
            };
            let envelope = envelope_for_message(socket_path, message_id).await?;
            let response = ipc_request(
                socket_path,
                Request::PrepareInviteResponse {
                    message_id: envelope.id.clone(),
                    action,
                },
            )
            .await?;
            let preview = match response {
                ResponseData::InviteResponsePreview { preview } => preview,
                _ => return Err(BridgeError::UnexpectedResponse),
            };
            let from_seed = preview.attendee_email.clone();
            invite_reply = Some(mxr_core::types::InlineCalendarReply {
                source_message_id: envelope.id.clone(),
                attendee_email: preview.attendee_email.clone(),
                partstat: match action {
                    mxr_protocol::CalendarInviteActionData::Accept => {
                        mxr_core::types::CalendarPartstat::Accepted
                    }
                    mxr_protocol::CalendarInviteActionData::Tentative => {
                        mxr_core::types::CalendarPartstat::Tentative
                    }
                    mxr_protocol::CalendarInviteActionData::Decline => {
                        mxr_core::types::CalendarPartstat::Declined
                    }
                },
                ics_body: String::new(),
            });
            (
                ComposeKind::Reply {
                    reply_all: false,
                    in_reply_to: String::new(),
                    references: Vec::new(),
                    thread_id: None,
                    to: preview.organizer_email,
                    cc: String::new(),
                    subject: preview.subject,
                    thread_context: String::new(),
                },
                envelope.account_id,
                None,
                from_seed,
            )
        }
    };

    let account = account_summary(socket_path, &account_id).await?;
    let compose_from = if from_seed.trim().is_empty() {
        account.email.clone()
    } else {
        from_seed
    };
    let (draft_path, resolved_cursor_line) =
        mxr_compose::create_draft_file_async(kind, &compose_from)
            .await
            .map_err(|error| BridgeError::Ipc(error.to_string()))?;
    if let Some(reply) = &invite_reply {
        write_invite_reply_sidecar(&draft_path, reply).await?;
    }
    let initial = compose_draft_from_file(
        &draft_path.display().to_string(),
        &account.account_id.to_string(),
        None,
        ComposeDraftValidation::Incomplete,
    )
    .await?;
    write_draft_session_metadata(&draft_path, &initial).await?;
    let mut session = load_compose_session(&draft_path).await?;
    if let Some(cursor_line) = cursor_line {
        session["cursorLine"] = json!(cursor_line);
    } else {
        session["cursorLine"] = json!(resolved_cursor_line);
    }
    session["accountId"] = json!(account.account_id);
    session["kind"] = json!(compose_kind_name(&request.kind));
    session["editorCommand"] = json!(resolved_editor_command());
    Ok(session)
}

fn compose_kind_name(kind: &ComposeSessionKindRequest) -> &'static str {
    match kind {
        ComposeSessionKindRequest::New => "new",
        ComposeSessionKindRequest::Reply => "reply",
        ComposeSessionKindRequest::ReplyAll => "reply_all",
        ComposeSessionKindRequest::Forward => "forward",
        ComposeSessionKindRequest::InviteReply => "invite_reply",
    }
}

fn draft_session_metadata_path(path: &Path) -> PathBuf {
    path.with_extension("draft.json")
}

async fn compose_recovery_source(path: &Path) -> Result<Option<String>, BridgeError> {
    match tokio::fs::read(draft_session_metadata_path(path)).await {
        Ok(bytes) => {
            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|error| BridgeError::Ipc(error.to_string()))?;
            Ok(value
                .get("compose_recovery_source")
                .and_then(|source| source.as_str())
                .map(str::to_owned))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(BridgeError::Ipc(error.to_string())),
    }
}

async fn write_recovery_metadata(
    path: &Path,
    draft: &Draft,
    source: &str,
) -> Result<(), BridgeError> {
    let mut value =
        serde_json::to_value(draft).map_err(|error| BridgeError::Ipc(error.to_string()))?;
    value["compose_recovery_source"] = json!(source);
    value["compose_workspace"] = json!(workspace_owner::captured());
    value["compose_browser"] = json!(remote_browser::session_id());
    replace_compose_file(&draft_session_metadata_path(path), value.to_string()).await
}

async fn require_canonical_compose(path: &Path) -> Result<(), BridgeError> {
    workspace_owner::require_sidecar(path).await?;
    if compose_recovery_source(path).await?.is_some() {
        return Err(BridgeError::BadRequest("These edits are preserved locally. Open the saved draft before sending, scheduling or saving to the provider.".into()));
    }
    Ok(())
}

async fn read_draft_session_metadata(path: &Path) -> Result<Option<Draft>, BridgeError> {
    match tokio::fs::read(draft_session_metadata_path(path)).await {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| BridgeError::Ipc(error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(BridgeError::Ipc(error.to_string())),
    }
}

fn compose_content_with_accepted_attachments(
    content: &str,
    accepted: &Draft,
) -> Result<String, BridgeError> {
    let (mut frontmatter, _) = parse_compose_content(content)?;
    let attach =
        mxr_compose::draft_codec::frontmatter_from_draft(accepted, &frontmatter.from).attach;
    if frontmatter.attach == attach {
        return Ok(content.to_string());
    }
    frontmatter.attach = attach;
    let suffix = content
        .trim_start()
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map(|(_, suffix)| suffix)
        .ok_or(BridgeError::UnexpectedResponse)?;
    let header = render_compose_file(&frontmatter, "", None)
        .map_err(|error| BridgeError::Ipc(error.to_string()))?;
    Ok(format!(
        "{}{suffix}",
        header
            .strip_suffix("\n\n")
            .ok_or(BridgeError::UnexpectedResponse)?
    ))
}

async fn write_draft_session_metadata(path: &Path, draft: &Draft) -> Result<(), BridgeError> {
    let mut value =
        serde_json::to_value(draft).map_err(|error| BridgeError::Ipc(error.to_string()))?;
    value["compose_workspace"] = json!(workspace_owner::captured());
    value["compose_browser"] = json!(remote_browser::session_id());
    let bytes = serde_json::to_vec(&value).map_err(|error| BridgeError::Ipc(error.to_string()))?;
    let metadata = draft_session_metadata_path(path);
    replace_compose_file(
        &metadata,
        String::from_utf8(bytes).map_err(|error| BridgeError::Ipc(error.to_string()))?,
    )
    .await
}

fn ensure_compose_revision(draft: &Draft, expected: Option<i64>) -> Result<(), BridgeError> {
    if expected != draft.revision {
        return Err(BridgeError::DraftConflict {
            message: "This draft was changed in another window".into(),
            details: Some(
                json!({ "expected_revision": expected, "current_revision": draft.revision }),
            ),
        });
    }
    Ok(())
}

async fn persist_compose_draft(
    socket_path: &Path,
    path: &Path,
    draft: Draft,
    expected_revision: Option<i64>,
) -> Result<Draft, BridgeError> {
    if read_draft_session_metadata(path).await?.is_none() {
        write_draft_session_metadata(path, &draft).await?;
    }
    let accepted = submit_compose_draft(socket_path, draft, expected_revision).await?;
    let committed = async {
        let content = read_compose_file(path).await?;
        let canonical_content = compose_content_with_accepted_attachments(&content, &accepted)?;
        if canonical_content != content {
            replace_compose_file(path, canonical_content).await?;
        }
        write_draft_session_metadata(path, &accepted).await
    }
    .await;
    committed.map_err(|error| error.with_compose_evidence(Some(&accepted), None))?;
    Ok(accepted)
}

async fn submit_compose_draft(
    socket_path: &Path,
    mut draft: Draft,
    expected_revision: Option<i64>,
) -> Result<Draft, BridgeError> {
    if expected_revision.is_some() {
        if let ResponseData::Draft { draft: canonical } = ipc_request(
            socket_path,
            Request::GetDraft {
                draft_id: draft.id.clone(),
            },
        )
        .await?
        {
            if canonical.revision != expected_revision {
                return Err(BridgeError::DraftConflict {
                    message: "This draft was changed in another window".into(),
                    details: Some(
                        json!({"expected_revision": expected_revision, "current_revision": canonical.revision}),
                    ),
                });
            }
            let mut comparable = draft.clone();
            comparable.revision = canonical.revision;
            comparable.created_at = canonical.created_at;
            comparable.updated_at = canonical.updated_at;
            if comparable
                .managed_attachments
                .as_ref()
                .is_some_and(Vec::is_empty)
                && canonical.managed_attachments.is_none()
            {
                comparable.managed_attachments = None;
            }
            if serde_json::to_value(comparable)
                .map_err(|error| BridgeError::Ipc(error.to_string()))?
                == serde_json::to_value(&canonical)
                    .map_err(|error| BridgeError::Ipc(error.to_string()))?
            {
                return Ok(canonical);
            }
        }
    }
    draft.revision = expected_revision;
    let request = if expected_revision.is_some() {
        Request::UpdateDraft { draft }
    } else {
        Request::SaveDraft { draft }
    };
    match ipc_request(socket_path, request).await? {
        ResponseData::Draft { draft } if draft.revision.is_some() => Ok(draft),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn load_compose_session(path: &Path) -> Result<serde_json::Value, BridgeError> {
    let raw_content = read_compose_file(path).await?;
    let metadata = read_draft_session_metadata(path).await?;
    let mut session = compose_session_from_snapshot(path, &raw_content, metadata.as_ref())?;
    session["recoverySourcePath"] = json!(compose_recovery_source(path).await?);
    session["workspace"] = json!(workspace_owner::sidecar_owner(path).await?);
    Ok(session)
}

fn compose_session_from_snapshot(
    path: &Path,
    raw_content: &str,
    metadata: Option<&Draft>,
) -> Result<serde_json::Value, BridgeError> {
    let (frontmatter, body) = parse_compose_content(raw_content)?;
    let preview_html = if let Some(source) = &frontmatter.forward_source {
        match mxr_compose::forward::content(source, &body)
            .map_err(|error| BridgeError::InvalidDraft(error.to_string()))?
        {
            DraftContent::Html { html, .. } => html,
            DraftContent::Markdown { source } => render_markdown(&source).html,
        }
    } else {
        render_markdown(&body).html
    };
    let issues = validate_draft(&frontmatter, &body)
        .into_iter()
        .map(compose_issue_view)
        .collect::<Vec<_>>();
    Ok(json!({
        "draftId": metadata.as_ref().map(|draft| draft.id.clone()),
        "draftIntent": metadata.as_ref().map(|draft| draft.intent),
        "revision": metadata.as_ref().and_then(|draft| draft.revision),
        "accountId": metadata.as_ref().map(|draft| draft.account_id.clone()),
        "draftPath": path.display().to_string(),
        "rawContent": raw_content,
        "frontmatter": frontmatter,
        "bodyMarkdown": body,
        "previewHtml": preview_html,
        "issues": issues,
    }))
}

fn compose_issue_view(issue: ComposeValidation) -> ComposeIssueView {
    match issue {
        ComposeValidation::MissingRecipients => ComposeIssueView {
            severity: "error",
            message: "Add at least one recipient".into(),
        },
        ComposeValidation::Error(message) => ComposeIssueView {
            severity: "error",
            message,
        },
        ComposeValidation::Warning(message) => ComposeIssueView {
            severity: "warning",
            message,
        },
    }
}

fn extract_compose_context(content: &str) -> Option<String> {
    const CONTEXT_MARKER: &str = "# --- context (stripped before sending) ---";
    let marker_index = content.find(CONTEXT_MARKER)?;
    let lines = content[marker_index + CONTEXT_MARKER.len()..]
        .lines()
        .map(|line| {
            line.strip_prefix("# ")
                .or_else(|| line.strip_prefix('#'))
                .unwrap_or(line)
        })
        .map(str::trim_end)
        .collect::<Vec<_>>();
    let context = lines.join("\n").trim().to_string();
    if context.is_empty() {
        None
    } else {
        Some(context)
    }
}

/// Parse a compose file the user (or their `$EDITOR`) wrote. A parse failure
/// is a problem with the draft, not with the bridge or daemon.
fn parse_compose_content(content: &str) -> Result<(ComposeFrontmatter, String), BridgeError> {
    parse_compose_file(content).map_err(|error| BridgeError::InvalidDraft(error.to_string()))
}

fn extract_in_reply_to(content: &str) -> Result<Option<String>, BridgeError> {
    let (frontmatter, _) = parse_compose_content(content)?;
    Ok(frontmatter.in_reply_to)
}

fn extract_references(content: &str) -> Result<Vec<String>, BridgeError> {
    let (frontmatter, _) = parse_compose_content(content)?;
    Ok(frontmatter.references)
}

fn extract_thread_id(content: &str) -> Result<Option<String>, BridgeError> {
    let (frontmatter, _) = parse_compose_content(content)?;
    Ok(frontmatter.thread_id)
}

#[derive(Clone, Copy)]
enum ComposeDraftValidation {
    Incomplete,
    Save,
    Send,
}

fn validate_frontmatter_header_controls(
    frontmatter: &ComposeFrontmatter,
) -> Result<(), BridgeError> {
    for (field, value) in [
        ("to", frontmatter.to.as_str()),
        ("cc", frontmatter.cc.as_str()),
        ("bcc", frontmatter.bcc.as_str()),
        ("from", frontmatter.from.as_str()),
        ("subject", frontmatter.subject.as_str()),
    ] {
        if mxr_compose::contains_header_control_chars(value) {
            return Err(BridgeError::InvalidDraft(format!(
                "Draft errors: {field} contains forbidden control characters"
            )));
        }
    }
    if frontmatter
        .in_reply_to
        .as_deref()
        .is_some_and(mxr_compose::contains_header_control_chars)
    {
        return Err(BridgeError::InvalidDraft(
            "Draft errors: in-reply-to contains forbidden control characters".into(),
        ));
    }
    if frontmatter
        .references
        .iter()
        .any(|reference| mxr_compose::contains_header_control_chars(reference))
    {
        return Err(BridgeError::InvalidDraft(
            "Draft errors: references contains forbidden control characters".into(),
        ));
    }
    Ok(())
}

fn validate_compose_submission(
    frontmatter: &ComposeFrontmatter,
    body: &str,
    validation: ComposeDraftValidation,
) -> Result<(), BridgeError> {
    validate_frontmatter_header_controls(frontmatter)?;
    let issues = match validation {
        ComposeDraftValidation::Incomplete => return Ok(()),
        ComposeDraftValidation::Save => mxr_compose::validate_draft_for_save(frontmatter, body),
        ComposeDraftValidation::Send => validate_draft(frontmatter, body),
    };
    for issue in issues {
        match issue {
            ComposeValidation::MissingRecipients => {
                return Err(BridgeError::InvalidDraft(
                    "Draft errors: Add at least one recipient".into(),
                ))
            }
            ComposeValidation::Error(message) => {
                return Err(BridgeError::InvalidDraft(format!(
                    "Draft errors: {message}"
                )))
            }
            ComposeValidation::Warning(_) => {}
        }
    }
    Ok(())
}

/// Build the daemon `Draft` a compose file describes.
///
/// `draft_id` names the stored draft this session is editing, when there is
/// one: carrying it through is what lets a save land on the draft the user
/// opened instead of storing a second copy of it. A session with no stored
/// draft behind it mints a fresh id, so saving creates one.
async fn compose_draft_from_file(
    draft_path: &str,
    account_id: &str,
    draft_id: Option<DraftId>,
    validation: ComposeDraftValidation,
) -> Result<Draft, BridgeError> {
    let raw_content = read_compose_file(Path::new(draft_path)).await?;
    let metadata = read_draft_session_metadata(Path::new(draft_path)).await?;
    compose_draft_from_snapshot(
        draft_path,
        account_id,
        draft_id,
        validation,
        &raw_content,
        metadata,
    )
    .await
}

async fn compose_draft_from_snapshot(
    draft_path: &str,
    account_id: &str,
    draft_id: Option<DraftId>,
    validation: ComposeDraftValidation,
    raw_content: &str,
    metadata: Option<Draft>,
) -> Result<Draft, BridgeError> {
    let (frontmatter, body) = parse_compose_content(raw_content)?;
    if remote_browser::proof().is_some() {
        let allowed = metadata
            .as_ref()
            .and_then(|draft| draft.managed_attachments.as_ref());
        if frontmatter.attach.iter().any(|reference| {
            !allowed.is_some_and(|resources| {
                resources.iter().any(|resource| {
                    *reference == format!("mxr-resource:{}/{}", resource.id, resource.filename)
                })
            })
        }) {
            return Err(BridgeError::BadRequest(
                "Remote drafts use portable uploads; host file paths are unavailable".into(),
            ));
        }
    }
    validate_compose_submission(&frontmatter, &body, validation)?;
    if let Some(mut existing) = metadata {
        if draft_id.as_ref().is_some_and(|id| id != &existing.id)
            || (existing.revision.is_some() && existing.account_id != parse_account_id(account_id)?)
        {
            return Err(BridgeError::BadRequest(
                "compose session identity does not match request".into(),
            ));
        }
        existing.account_id = parse_account_id(account_id)?;
        return mxr_compose::draft_codec::apply_edited_compose_file(
            &existing,
            raw_content,
            Utc::now(),
        )
        .map_err(|error| BridgeError::InvalidDraft(error.to_string()));
    }
    if draft_id.is_some() {
        return Err(BridgeError::BadRequest(
            "saved draft session is missing its revision; reopen the draft".into(),
        ));
    }
    let now = Utc::now();
    let mut draft = Draft {
        revision: None,
        id: draft_id.unwrap_or_default(),
        account_id: parse_account_id(account_id)?,
        from: mxr_compose::draft_codec::parse_from_field(&frontmatter.from)
            .map_err(|error| BridgeError::InvalidDraft(error.to_string()))?,
        reply_headers: frontmatter
            .in_reply_to
            .as_ref()
            .map(|in_reply_to| ReplyHeaders {
                in_reply_to: in_reply_to.clone(),
                references: frontmatter.references.clone(),
                thread_id: frontmatter.thread_id.clone(),
            }),
        intent: frontmatter.intent,
        to: mxr_compose::parse_strict_address_list("to", &frontmatter.to)
            .map_err(BridgeError::InvalidDraft)?,
        cc: mxr_compose::parse_strict_address_list("cc", &frontmatter.cc)
            .map_err(BridgeError::InvalidDraft)?,
        bcc: mxr_compose::parse_strict_address_list("bcc", &frontmatter.bcc)
            .map_err(BridgeError::InvalidDraft)?,
        subject: frontmatter.subject.clone(),
        content: DraftContent::markdown(body),
        managed_attachments: None,
        attachments: frontmatter.attach.iter().map(PathBuf::from).collect(),
        inline_assets: Vec::new(),
        inline_calendar_reply: read_invite_reply_sidecar(Path::new(draft_path)).await?,
        created_at: now,
        updated_at: now,
    };
    mxr_compose::forward::apply(&mut draft, &frontmatter)
        .map_err(|error| BridgeError::InvalidDraft(error.to_string()))?;
    Ok(draft)
}

/// Outcome of asking the bridge to open a saved draft in the browser composer.
enum RestoredComposeSession {
    /// A markdown draft: a compose file exists on disk and can be edited.
    Editable(serde_json::Value),
    /// A draft whose body is a supplied HTML document. The markdown compose
    /// file cannot represent it, so no compose file is written and no editing
    /// session exists — the client gets the document for read-only preview and
    /// nothing it does can write back.
    HtmlNotEditable { preview_html: String },
}

async fn restore_saved_draft_session(
    state: &AppState,
    draft_id: DraftId,
) -> Result<RestoredComposeSession, BridgeError> {
    let socket_path = &state.config.socket_path;
    let draft = saved_draft(socket_path, &draft_id).await?;
    let forward_source = mxr_compose::forward::stored_source(&draft);
    let body = match &draft.content {
        mxr_core::DraftContent::Html { html, .. } if forward_source.is_none() => {
            return Ok(RestoredComposeSession::HtmlNotEditable {
                preview_html: html.clone(),
            });
        }
        content => {
            let text = content.analysis_text();
            if forward_source.is_some()
                && text.starts_with(mxr_compose::body_regions::FORWARD_HEADER)
            {
                format!("\n\n{text}")
            } else {
                text.to_owned()
            }
        }
    };
    if draft.revision.is_none() {
        return Err(BridgeError::BadRequest(
            "Daemon does not support durable draft revisions; upgrade before editing".into(),
        ));
    }
    let account = account_summary(socket_path, &draft.account_id).await?;
    let owner = workspace_owner::captured();
    let owner_key =
        serde_json::to_string(&owner).map_err(|error| BridgeError::Ipc(error.to_string()))?;
    let session_key = format!(
        "{}:{owner_key}:{:?}",
        draft.id,
        remote_browser::session_id()
    );
    let mut active_sessions = state.active_compose_sessions.lock().await;
    if let Some(active_path) = active_sessions.get(&session_key).cloned() {
        if tokio::fs::try_exists(&active_path).await.unwrap_or(false) {
            workspace_owner::require_sidecar(&active_path).await?;
            if let Some(active_draft) = read_draft_session_metadata(&active_path).await? {
                if active_draft.id == draft.id && active_draft.revision == draft.revision {
                    let mut session = load_compose_session(&active_path).await?;
                    session["accountId"] = json!(account.account_id);
                    session["draftIntent"] = json!(active_draft.intent);
                    session["kind"] = json!("new");
                    session["editorCommand"] = json!(resolved_editor_command());
                    return Ok(RestoredComposeSession::Editable(session));
                }
            }
        }
        active_sessions.remove(&session_key);
    }
    let (draft_path, cursor_line) = mxr_compose::create_draft_file_async(
        ComposeKind::New {
            to: String::new(),
            subject: draft.subject.clone(),
        },
        &account.email,
    )
    .await
    .map_err(|error| BridgeError::Ipc(error.to_string()))?;

    let mut frontmatter = mxr_compose::draft_codec::frontmatter_from_draft(&draft, &account.email);
    frontmatter.forward_source = forward_source;
    let rendered = render_compose_file(&frontmatter, &body, None)
        .map_err(|error| BridgeError::Ipc(error.to_string()))?;
    write_compose_file(&draft_path, rendered).await?;

    write_draft_session_metadata(&draft_path, &draft).await?;
    active_sessions.insert(session_key, draft_path.clone());
    let mut session = load_compose_session(&draft_path).await?;
    session["cursorLine"] = json!(cursor_line);
    session["accountId"] = json!(account.account_id);
    session["kind"] = json!("new");
    session["draftIntent"] = json!(draft.intent);
    session["editorCommand"] = json!(resolved_editor_command());
    Ok(RestoredComposeSession::Editable(session))
}

async fn saved_draft(socket_path: &Path, draft_id: &DraftId) -> Result<Draft, BridgeError> {
    let lookup = Request::GetDraft {
        draft_id: draft_id.clone(),
    };
    match ipc_request(socket_path, lookup).await? {
        ResponseData::Draft { draft } => Ok(draft),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

fn format_addresses(addresses: &[mxr_core::Address]) -> String {
    addresses
        .iter()
        .map(|address| match address.name.as_deref() {
            Some(name) if !name.trim().is_empty() => format!("{name} <{}>", address.email),
            _ => address.email.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn draft_summary_view(
    draft: Draft,
    send_at: Option<chrono::DateTime<Utc>>,
    sync: Option<&mxr_core::DraftSyncInfo>,
) -> serde_json::Value {
    json!({
        "id": draft.id,
        "account_id": draft.account_id,
        "subject": draft.subject,
        "recipients": format_addresses(&draft.to),
        "updated_at": draft.updated_at,
        "updated_at_label": format_date_label(draft.updated_at),
        "updated_at_full": format_date_full(draft.updated_at),
        "updated_at_relative": format!("edited {}", format_relative_label(draft.updated_at)),
        "attachment_count": (draft.attachments.len() + draft.managed_attachments.as_ref().map_or(0, Vec::len)),
        "content_kind": draft.content.kind_str(),
        "inline_asset_count": draft.inline_assets.len(),
        "revision": draft.revision,
        "send_at": send_at,
        "sync_state": sync.map_or(mxr_core::DraftSyncState::LocalOnly, |info| info.state),
        "provider_draft_id": sync.and_then(|info| info.provider_draft_id.as_deref()),
        "last_synced_at": sync.and_then(|info| info.last_synced_at),
        "sync_error": sync.and_then(|info| info.sync_error.as_deref()),
        "conflict": sync.and_then(|info| info.conflict.as_ref()),
    })
}

fn subscription_summary_view(subscription: SubscriptionSummary) -> serde_json::Value {
    json!({
        "account_id": subscription.account_id,
        "sender_name": subscription.sender_name,
        "sender_email": subscription.sender_email,
        "message_count": subscription.message_count,
        "opened_count": subscription.opened_count,
        "archived_unread_count": subscription.archived_unread_count,
        "latest_message_id": subscription.latest_message_id,
        "latest_thread_id": subscription.latest_thread_id,
        "latest_subject": subscription.latest_subject,
        "latest_snippet": subscription.latest_snippet,
        "latest_date": subscription.latest_date,
        "latest_has_attachments": subscription.latest_has_attachments,
        "unread": !subscription.latest_flags.contains(mxr_core::MessageFlags::READ),
    })
}

fn snoozed_summary_view(entry: &Snoozed, envelope: &Envelope) -> serde_json::Value {
    json!({
        "message_id": entry.message_id,
        "thread_id": envelope.thread_id,
        "sender": envelope
            .from
            .name
            .clone()
            .unwrap_or_else(|| envelope.from.email.clone()),
        "subject": envelope.subject,
        "snippet": envelope.snippet,
        "wake_at": entry.wake_at,
        "unread": !envelope.flags.contains(mxr_core::MessageFlags::READ),
        "has_attachments": envelope.has_attachments,
    })
}

/// Removes one copy made by `copy_recovery_attachments` and the UUID directory
/// that holds it. `remove_dir` only succeeds when the directory is empty.
async fn remove_copied_attachment(path: &Path) {
    let _ = tokio::fs::remove_file(path).await;
    if let Some(parent) = path.parent() {
        let _ = tokio::fs::remove_dir(parent).await;
    }
}

/// Recovery copies bridge-owned uploads; user-managed paths retain their existing
/// lifetime because deleting a compose session never deletes those files.
async fn copy_recovery_attachments(
    destination: &Path,
    content: &str,
    observed: &Draft,
) -> Result<(String, Draft, Vec<PathBuf>), BridgeError> {
    let (mut frontmatter, _) = parse_compose_content(content)?;
    let managed_root = std::env::temp_dir().join("mxr-compose-attachments");
    let destination_dir = compose_attachment_dir(destination)?;
    let mut copied = Vec::new();
    let result = async {
        let mut paths: HashMap<PathBuf, PathBuf> = HashMap::new();
        for attachment in &mut frontmatter.attach {
            let source = PathBuf::from(&*attachment);
            if !source.starts_with(&managed_root) || source.starts_with(&destination_dir) {
                continue;
            }
            let target = if let Some(target) = paths.get(&source) {
                target.clone()
            } else {
                let bytes = tokio::fs::read(&source).await.map_err(|error| {
                    BridgeError::Ipc(format!(
                        "cannot preserve attachment {}: {error}",
                        source.display()
                    ))
                })?;
                let filename = safe_attachment_filename(
                    source
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("attachment"),
                );
                let target = compose_attachment_path(destination, &filename)?;
                let target_dir = target.parent().ok_or(BridgeError::UnexpectedResponse)?;
                tokio::fs::create_dir_all(target_dir)
                    .await
                    .map_err(|error| BridgeError::Ipc(error.to_string()))?;
                copied.push(target.clone());
                mxr_compose::private_tmp::write_private_async(&target, &bytes)
                    .await
                    .map_err(|error| BridgeError::Ipc(error.to_string()))?;
                paths.insert(source, target.clone());
                target
            };
            *attachment = target.display().to_string();
        }
        let suffix = content
            .trim_start()
            .strip_prefix("---")
            .and_then(|rest| rest.split_once("\n---"))
            .map(|(_, suffix)| suffix)
            .ok_or(BridgeError::UnexpectedResponse)?;
        let header = render_compose_file(&frontmatter, "", None)
            .map_err(|error| BridgeError::Ipc(error.to_string()))?;
        let rendered = format!(
            "{}{suffix}",
            header
                .strip_suffix("\n\n")
                .ok_or(BridgeError::UnexpectedResponse)?
        );
        let draft = mxr_compose::draft_codec::apply_edited_compose_file(
            observed,
            &rendered,
            observed.updated_at,
        )
        .map_err(|error| BridgeError::InvalidDraft(error.to_string()))?;
        Ok((rendered, draft))
    }
    .await;
    match result {
        Ok((rendered, draft)) => Ok((rendered, draft, copied)),
        Err(error) => {
            for path in copied {
                remove_copied_attachment(&path).await;
            }
            Err(error)
        }
    }
}

async fn preserve_compose_snapshot(
    source: &Path,
    content: &str,
    observed: &Draft,
) -> Result<RecoveredComposeSession, BridgeError> {
    let dir = mxr_compose::private_tmp::private_scratch_dir()
        .map_err(|error| BridgeError::Ipc(error.to_string()))?;
    let path = dir.join(format!("mxr-compose-recovery-{}.md", Uuid::now_v7()));
    let saved = async {
        let (content, draft, _) = copy_recovery_attachments(&path, content, observed).await?;
        mxr_compose::private_tmp::write_private_async(&path, content.as_bytes())
            .await
            .map_err(|error| BridgeError::Ipc(error.to_string()))?;
        write_recovery_metadata(&path, &draft, &source.display().to_string()).await?;
        Ok(RecoveredComposeSession {
            draft_path: path.display().to_string(),
            draft_id: draft.id,
            revision: draft.revision,
            attachment_paths: draft
                .attachments
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
        })
    }
    .await;
    if saved.is_err() {
        let _ = tokio::fs::remove_file(&path).await;
        let _ = tokio::fs::remove_file(draft_session_metadata_path(&path)).await;
        let _ = remove_compose_attachment_dir(&path).await;
    }
    saved
}

async fn replace_compose_file(path: &Path, content: String) -> Result<(), BridgeError> {
    let temporary = path.with_extension(format!("tmp-{}", Uuid::now_v7()));
    let result = async {
        mxr_compose::private_tmp::write_private_async(&temporary, content.as_bytes()).await?;
        tokio::fs::rename(&temporary, path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temporary).await;
    }
    result.map_err(|error| BridgeError::Ipc(error.to_string()))
}

async fn read_compose_file(path: &Path) -> Result<String, BridgeError> {
    mxr_compose::read_draft_file_async(path)
        .await
        .map_err(|error| BridgeError::Ipc(error.to_string()))
}

async fn write_compose_file(path: &Path, content: String) -> Result<(), BridgeError> {
    mxr_compose::write_draft_file_async(path, &content)
        .await
        .map_err(|error| BridgeError::Ipc(error.to_string()))
}

async fn remove_compose_file(path: &Path) -> Result<(), BridgeError> {
    mxr_compose::delete_draft_file_async(path)
        .await
        .map_err(|error| BridgeError::Ipc(error.to_string()))?;
    match tokio::fs::remove_file(draft_session_metadata_path(path)).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(BridgeError::Ipc(error.to_string())),
    }
}

/// Sidecar holding a compose session's iTIP REPLY payload, next to the draft
/// file (`…/mxr-draft-<id>.md.invite.json`). The compose file format has no
/// place for the ICS/PARTSTAT, so we persist it here and rebuild the Draft's
/// `inline_calendar_reply` at send time.
fn invite_reply_sidecar_path(draft_path: &Path) -> PathBuf {
    let mut name = draft_path.as_os_str().to_os_string();
    name.push(".invite.json");
    PathBuf::from(name)
}

async fn write_invite_reply_sidecar(
    draft_path: &Path,
    reply: &mxr_core::types::InlineCalendarReply,
) -> Result<(), BridgeError> {
    let json = serde_json::to_vec(reply).map_err(|error| BridgeError::Ipc(error.to_string()))?;
    tokio::fs::write(invite_reply_sidecar_path(draft_path), json)
        .await
        .map_err(|error| BridgeError::Ipc(error.to_string()))
}

async fn read_invite_reply_sidecar(
    draft_path: &Path,
) -> Result<Option<mxr_core::types::InlineCalendarReply>, BridgeError> {
    match tokio::fs::read(invite_reply_sidecar_path(draft_path)).await {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| BridgeError::Ipc(error.to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(BridgeError::Ipc(error.to_string())),
    }
}

async fn remove_invite_reply_sidecar(draft_path: &Path) -> Result<(), BridgeError> {
    match tokio::fs::remove_file(invite_reply_sidecar_path(draft_path)).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(BridgeError::Ipc(error.to_string())),
    }
}

fn compose_attachment_dir(path: &Path) -> Result<PathBuf, BridgeError> {
    let draft_stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| BridgeError::Ipc("invalid draft path for attachment".into()))?;
    Ok(std::env::temp_dir()
        .join("mxr-compose-attachments")
        .join(draft_stem))
}

/// Each copy gets its own UUID directory so the display name stays intact and
/// equal basenames still land on distinct bytes.
fn compose_attachment_path(draft_path: &Path, filename: &str) -> Result<PathBuf, BridgeError> {
    Ok(compose_attachment_dir(draft_path)?
        .join(Uuid::now_v7().to_string())
        .join(filename))
}

fn safe_attachment_filename(value: &str) -> String {
    let raw_name = Path::new(value)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("attachment");
    let sanitized = raw_name
        .chars()
        .map(|ch| match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' | ' ' => ch,
            _ => '_',
        })
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .to_string();
    if sanitized.is_empty() {
        "attachment".into()
    } else {
        sanitized
    }
}

async fn remove_compose_attachment_dir(path: &Path) -> Result<(), BridgeError> {
    let dir = compose_attachment_dir(path)?;
    match tokio::fs::remove_dir_all(dir).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(BridgeError::Ipc(error.to_string())),
    }
}

async fn default_account(socket_path: &Path) -> Result<(AccountId, String), BridgeError> {
    let mut accounts = match ipc_request(socket_path, Request::ListAccounts).await? {
        ResponseData::Accounts { accounts } => accounts,
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    if accounts.is_empty() {
        return Err(BridgeError::Ipc("No runtime account configured".into()));
    }
    let index = accounts
        .iter()
        .position(|account| account.is_default)
        .unwrap_or(0);
    let account = accounts.swap_remove(index);
    Ok((account.account_id, account.email))
}

async fn account_summary(
    socket_path: &Path,
    account_id: &AccountId,
) -> Result<mxr_protocol::AccountSummaryData, BridgeError> {
    match ipc_request(socket_path, Request::ListAccounts).await? {
        ResponseData::Accounts { accounts } => accounts
            .into_iter()
            .find(|account| &account.account_id == account_id)
            .ok_or_else(|| BridgeError::Ipc("Account not found for compose session".into())),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn envelope_for_message(
    socket_path: &Path,
    message_id: &str,
) -> Result<Envelope, BridgeError> {
    match ipc_request(
        socket_path,
        Request::GetEnvelope {
            message_id: parse_message_id(message_id)?,
        },
    )
    .await?
    {
        ResponseData::Envelope { envelope } => Ok(envelope),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

fn resolved_editor_command() -> String {
    std::env::var("EDITOR")
        .or_else(|_| std::env::var("VISUAL"))
        .unwrap_or_else(|_| "vi".to_string())
}

async fn request_account_operation(
    request_id: u64,
    socket_path: &Path,
    request: Request,
) -> Result<mxr_protocol::AccountOperationResult, BridgeError> {
    match ipc_request_with_id(socket_path, request_id, request).await? {
        ResponseData::AccountOperation { result } => Ok(result),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn run_account_save_workflow(
    request_id: u64,
    socket_path: &Path,
    account: mxr_protocol::AccountConfigData,
) -> Result<mxr_protocol::AccountOperationResult, BridgeError> {
    let mut result = if account
        .sync
        .as_ref()
        .is_some_and(|sync| matches!(sync, mxr_protocol::AccountSyncConfigData::Gmail { .. }))
    {
        request_account_operation(
            request_id,
            socket_path,
            Request::AuthorizeAccountConfig {
                account: account.clone(),
                reauthorize: false,
            },
        )
        .await?
    } else {
        empty_account_operation_result()
    };

    if result.auth.as_ref().is_some_and(|step| !step.ok) {
        return Ok(result);
    }

    merge_account_operation_result(
        &mut result,
        request_account_operation(
            request_id,
            socket_path,
            Request::UpsertAccountConfig {
                account: account.clone(),
            },
        )
        .await?,
    );

    if result.save.as_ref().is_some_and(|step| !step.ok) {
        return Ok(result);
    }

    merge_account_operation_result(
        &mut result,
        request_account_operation(
            request_id,
            socket_path,
            Request::TestAccountConfig { account },
        )
        .await?,
    );

    Ok(result)
}

fn empty_account_operation_result() -> mxr_protocol::AccountOperationResult {
    mxr_protocol::AccountOperationResult {
        ok: true,
        saved: false,
        summary: String::new(),
        save: None,
        auth: None,
        sync: None,
        send: None,
        device_code_url: None,
        device_code_user_code: None,
        tls_cert_sha256: None,
    }
}

fn merge_account_operation_result(
    base: &mut mxr_protocol::AccountOperationResult,
    next: mxr_protocol::AccountOperationResult,
) {
    base.ok &= next.ok;
    base.saved |= next.saved;
    if !next.summary.is_empty() {
        base.summary = next.summary;
    }
    if next.save.is_some() {
        base.save = next.save;
    }
    if next.auth.is_some() {
        base.auth = next.auth;
    }
    if next.sync.is_some() {
        base.sync = next.sync;
    }
    if next.send.is_some() {
        base.send = next.send;
    }
    if next.tls_cert_sha256.is_some() {
        base.tls_cert_sha256 = next.tls_cert_sha256;
    }
}

fn resolve_snooze_until(
    until: &str,
    config: &mxr_config::SnoozeConfig,
) -> Result<DateTime<Utc>, BridgeError> {
    mxr_config::snooze::parse_snooze_until(until, config)
        .ok_or_else(|| BridgeError::BadRequest(format!("invalid snooze time: {until}")))
}

#[derive(serde::Deserialize)]
struct SubscriptionsQuery {
    token: Option<String>,
    /// Omitted: the default account, as before.
    #[serde(default, alias = "account_id")]
    account: Option<String>,
}

async fn list_subscriptions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SubscriptionsQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, query.token.as_deref(), &state.config.auth_token)?;
    let account_id = query.account.as_deref().map(parse_account_id).transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::ListSubscriptions {
            all_accounts: account_id.is_none(),
            account_id,
            limit: 100,
        },
    )
    .await?
    {
        ResponseData::Subscriptions { subscriptions } => Ok(Json(json!({
            "subscriptions": subscriptions
                .into_iter()
                .map(subscription_summary_view)
                .collect::<Vec<_>>()
        }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct CreateSavedSearchBody {
    name: String,
    query: String,
    #[serde(default)]
    search_mode: Option<SearchMode>,
}

async fn create_saved_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CreateSavedSearchBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let response = ipc_request(
        &state.config.socket_path,
        Request::CreateSavedSearch {
            name: body.name,
            query: body.query,
            account_id: None,
            search_mode: body.search_mode.unwrap_or(SearchMode::Lexical),
        },
    )
    .await?;
    match response {
        ResponseData::SavedSearchData { search } => {
            Ok(Json(serde_json::to_value(search).map_err(|err| {
                BridgeError::Ipc(format!("serialize saved search: {err}"))
            })?))
        }
        ResponseData::Ack => Ok(Json(json!({ "ok": true }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct DeleteSavedSearchBody {
    name: String,
}

async fn delete_saved_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<DeleteSavedSearchBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_request(
        &state.config.socket_path,
        Request::DeleteSavedSearch { name: body.name },
    )
    .await
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct UpdateSavedSearchBody {
    name: String,
    #[serde(default)]
    new_name: Option<String>,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    search_mode: Option<SearchMode>,
    #[serde(default)]
    sort: Option<mxr_core::types::SortOrder>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    position: Option<i32>,
}

async fn update_saved_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<UpdateSavedSearchBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let response = ipc_request(
        &state.config.socket_path,
        Request::UpdateSavedSearch {
            name: body.name,
            new_name: body.new_name,
            query: body.query,
            search_mode: body.search_mode,
            sort: body.sort,
            icon: body.icon,
            position: body.position,
        },
    )
    .await?;
    match response {
        ResponseData::SavedSearchData { search } => {
            Ok(Json(serde_json::to_value(search).map_err(|err| {
                BridgeError::Ipc(format!("serialize saved search: {err}"))
            })?))
        }
        ResponseData::Ack => Ok(Json(json!({ "ok": true }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct CreateLabelBody {
    name: String,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
}

async fn create_label(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CreateLabelBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    label_response(
        ipc_request(
            &state.config.socket_path,
            Request::CreateLabel {
                name: body.name,
                color: body.color,
                account_id,
            },
        )
        .await?,
    )
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct RenameLabelBody {
    old: String,
    new: String,
    #[serde(default)]
    account_id: Option<String>,
}

async fn rename_label(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<RenameLabelBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    label_response(
        ipc_request(
            &state.config.socket_path,
            Request::RenameLabel {
                old: body.old,
                new: body.new,
                account_id,
            },
        )
        .await?,
    )
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct DeleteLabelBody {
    name: String,
    #[serde(default)]
    account_id: Option<String>,
}

async fn delete_label(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<DeleteLabelBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    ack_request(
        &state.config.socket_path,
        Request::DeleteLabel {
            name: body.name,
            account_id,
        },
    )
    .await
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct CategoryQuery {
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    category_id: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
    #[serde(default)]
    offset: Option<u32>,
}

async fn list_categories(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Query(query): Query<CategoryQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let data = ipc_request(
        &state.config.socket_path,
        Request::ListCategories { account_id },
    )
    .await?;
    match data {
        ResponseData::Categories { categories } => Ok(Json(json!({"categories": categories}))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn list_category_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Query(query): Query<CategoryQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let category_id = query
        .category_id
        .as_deref()
        .ok_or_else(|| BridgeError::BadRequest("category_id is required".into()))?
        .parse()
        .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))?;
    let account_id = query
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::ListCategoryMessages {
            category_id,
            account_id,
            limit: query.limit.unwrap_or(50),
            offset: query.offset.unwrap_or(0),
        },
    )
    .await?
    {
        ResponseData::CategoryMessages {
            envelopes,
            total,
            has_more,
        } => Ok(Json(
            json!({"envelopes":envelopes,"total":total,"has_more":has_more}),
        )),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct CategoryMembershipStateBody {
    account_id: Option<String>,
    message_ids: Vec<String>,
    category_ids: Vec<String>,
}

async fn get_category_memberships(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CategoryMembershipStateBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let message_ids = body
        .message_ids
        .iter()
        .map(|id| {
            id.parse()
                .map_err(|_| BridgeError::BadRequest("invalid message_id".into()))
        })
        .collect::<Result<_, _>>()?;
    let category_ids = body
        .category_ids
        .iter()
        .map(|id| {
            id.parse()
                .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))
        })
        .collect::<Result<_, _>>()?;
    match ipc_request(
        &state.config.socket_path,
        Request::GetCategoryMemberships {
            account_id,
            message_ids,
            category_ids,
        },
    )
    .await?
    {
        ResponseData::CategoryMembershipStates { states } => Ok(Json(json!({"states":states}))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct CategoryNameBody {
    name: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct CategoryNamePreviewBody {
    #[serde(default)]
    category_id: Option<String>,
    name: String,
}

async fn preview_category_name(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CategoryNamePreviewBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let category_id = body
        .category_id
        .as_deref()
        .map(|id| {
            id.parse()
                .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))
        })
        .transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::PreviewCategoryName {
            category_id,
            name: body.name,
        },
    )
    .await?
    {
        ResponseData::CategoryNamePreview {
            normalized_name,
            available,
        } => Ok(Json(
            json!({"normalized_name":normalized_name,"available":available}),
        )),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn create_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CategoryNameBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::CreateCategory { name: body.name },
    )
    .await?
    {
        ResponseData::Categories { categories } => Ok(Json(json!({"categories":categories}))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct RenameCategoryBody {
    category_id: String,
    name: String,
}

async fn rename_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<RenameCategoryBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let category_id = body
        .category_id
        .parse()
        .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))?;
    match ipc_request(
        &state.config.socket_path,
        Request::RenameCategory {
            category_id,
            new_name: body.name,
        },
    )
    .await?
    {
        ResponseData::Categories { categories } => Ok(Json(json!({"categories":categories}))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct CategoryMembershipBody {
    #[serde(default)]
    account_id: Option<String>,
    #[serde(default)]
    message_ids: Vec<String>,
    #[serde(default)]
    add_category_ids: Vec<String>,
    #[serde(default)]
    remove_category_ids: Vec<String>,
}

async fn preview_category_membership(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CategoryMembershipBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let account_id = body
        .account_id
        .as_deref()
        .map(parse_account_id)
        .transpose()?;
    let message_ids = body
        .message_ids
        .iter()
        .map(|id| {
            id.parse()
                .map_err(|_| BridgeError::BadRequest("invalid message_id".into()))
        })
        .collect::<Result<_, _>>()?;
    let add_category_ids = body
        .add_category_ids
        .iter()
        .map(|id| {
            id.parse()
                .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))
        })
        .collect::<Result<_, _>>()?;
    let remove_category_ids = body
        .remove_category_ids
        .iter()
        .map(|id| {
            id.parse()
                .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))
        })
        .collect::<Result<_, _>>()?;
    match ipc_request(
        &state.config.socket_path,
        Request::PreviewCategoryMembership {
            account_id,
            message_ids,
            add_category_ids,
            remove_category_ids,
        },
    )
    .await?
    {
        ResponseData::CategoryMembershipPreview { preview } => Ok(Json(
            serde_json::to_value(preview).map_err(|e| BridgeError::Ipc(e.to_string()))?,
        )),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct CategoryTokenBody {
    preview_token: String,
}
#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct CategoryUndoBody {
    mutation_id: String,
}

async fn apply_category_membership(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CategoryTokenBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ApplyCategoryMembership {
            preview_token: body.preview_token,
        },
    )
    .await?
    {
        ResponseData::CategoryMembershipApplied {
            mutation_id,
            added,
            removed,
        } => Ok(Json(
            json!({"mutation_id":mutation_id,"added":added,"removed":removed}),
        )),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
struct DeleteCategoryBody {
    #[serde(default)]
    category_id: Option<String>,
    #[serde(default)]
    preview_token: Option<String>,
}

async fn delete_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<DeleteCategoryBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let request = if let Some(preview_token) = body.preview_token {
        Request::DeleteCategory { preview_token }
    } else {
        Request::PreviewDeleteCategory {
            category_id: body
                .category_id
                .ok_or_else(|| {
                    BridgeError::BadRequest("category_id is required for preview".into())
                })?
                .parse()
                .map_err(|_| BridgeError::BadRequest("invalid category_id".into()))?,
        }
    };
    match ipc_request(&state.config.socket_path, request).await? {
        ResponseData::CategoryDeletePreview { preview } => Ok(Json(
            serde_json::to_value(preview).map_err(|e| BridgeError::Ipc(e.to_string()))?,
        )),
        ResponseData::CategoryDeleted { category_id, name } => {
            Ok(Json(json!({"category_id":category_id,"name":name})))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn undo_category_membership(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<CategoryUndoBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let mutation_id = body.mutation_id;
    match ipc_request(
        &state.config.socket_path,
        Request::UndoCategoryMembership { mutation_id },
    )
    .await?
    {
        ResponseData::CategoryMembershipUndone { restored, skipped } => {
            Ok(Json(json!({"restored":restored,"skipped":skipped})))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

/// Label create and rename answer with the stored label.
fn label_response(response: ResponseData) -> Result<Json<serde_json::Value>, BridgeError> {
    match response {
        ResponseData::Label { label } => {
            Ok(Json(serde_json::to_value(label).map_err(|err| {
                BridgeError::Ipc(format!("serialize label: {err}"))
            })?))
        }
        ResponseData::Ack => Ok(Json(json!({ "ok": true }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn list_drafts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    let drafts = match ipc_request(&state.config.socket_path, Request::ListDrafts).await? {
        ResponseData::Drafts { drafts } => drafts,
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    let send_at_by_draft = match ipc_request(
        &state.config.socket_path,
        Request::ListScheduledSends { account_id: None },
    )
    .await?
    {
        ResponseData::ScheduledSends { sends } => sends
            .into_iter()
            .map(|send| (send.draft_id, send.send_at))
            .collect::<std::collections::HashMap<_, _>>(),
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    let sync_by_draft = match ipc_request(
        &state.config.socket_path,
        Request::ListDraftSyncStatuses { account_id: None },
    )
    .await?
    {
        ResponseData::DraftSyncStatuses { statuses } => statuses
            .into_iter()
            .map(|status| (status.draft_id.clone(), status))
            .collect::<std::collections::HashMap<_, _>>(),
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    Ok(Json(json!({
        "drafts": drafts
            .into_iter()
            .map(|draft| {
                let send_at = send_at_by_draft.get(&draft.id).copied();
                let sync = sync_by_draft.get(&draft.id);
                draft_summary_view(draft, send_at, sync)
            })
            .collect::<Vec<_>>()
    })))
}

async fn list_snoozed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(&state.config.socket_path, Request::ListSnoozed).await? {
        ResponseData::SnoozedMessages { snoozed } => {
            let message_ids = snoozed
                .iter()
                .map(|entry| entry.message_id.clone())
                .collect::<Vec<_>>();
            let envelopes =
                list_envelopes_by_message_ids(&state.config.socket_path, &message_ids).await?;
            Ok(Json(json!({
                "snoozed": snoozed
                    .into_iter()
                    .filter_map(|entry| {
                        envelopes
                            .iter()
                            .find(|envelope| envelope.id == entry.message_id)
                            .map(|envelope| snoozed_summary_view(&entry, envelope))
                    })
                    .collect::<Vec<_>>()
            })))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(serde::Deserialize)]
struct InvitesQuery {
    token: Option<String>,
    limit: Option<u32>,
    /// Omitted: every account.
    #[serde(default, alias = "account_id")]
    account: Option<String>,
}

async fn list_invites(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvitesQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, q.token.as_deref(), &state.config.auth_token)?;
    let limit = q.limit.unwrap_or(200);
    let account_id = q.account.as_deref().map(parse_account_id).transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::ListInvites { account_id, limit },
    )
    .await?
    {
        ResponseData::Invites { invites } => {
            let message_ids = invites
                .iter()
                .map(|invite| invite.message_id.clone())
                .collect::<Vec<_>>();
            let threads = list_envelopes_by_message_ids(&state.config.socket_path, &message_ids)
                .await?
                .into_iter()
                .map(|envelope| (envelope.id, envelope.thread_id))
                .collect::<HashMap<_, _>>();
            let invites = invites
                .iter()
                .map(|invite| InviteView {
                    thread_id: threads.get(&invite.message_id),
                    invite,
                })
                .collect::<Vec<_>>();
            Ok(Json(json!({ "invites": invites })))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Serialize)]
struct InviteView<'a> {
    #[serde(flatten)]
    invite: &'a mxr_protocol::CalendarInviteData,
    thread_id: Option<&'a ThreadId>,
}

#[derive(serde::Deserialize)]
struct CalendarEventsQuery {
    token: Option<String>,
    limit: Option<u32>,
    #[serde(default, alias = "account_id")]
    account: Option<String>,
    since_utc: Option<i64>,
}

async fn list_calendar_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CalendarEventsQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, q.token.as_deref(), &state.config.auth_token)?;
    let limit = q.limit.unwrap_or(200);
    let account_id = q.account.as_deref().map(parse_account_id).transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::ListCalendarEvents {
            account_id,
            limit,
            since_utc: q.since_utc,
        },
    )
    .await?
    {
        ResponseData::CalendarEvents { events } => Ok(Json(json!({ "events": events }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn export_calendar_ics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(message_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ExportCalendarIcs {
            message_id: parse_message_id(&message_id)?,
        },
    )
    .await?
    {
        ResponseData::CalendarIcs { ics, filename } => {
            Ok(Json(json!({ "ics": ics, "filename": filename })))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(serde::Deserialize)]
struct CalDavEventsQuery {
    token: Option<String>,
    start_utc: Option<i64>,
    end_utc: Option<i64>,
    limit: Option<u32>,
}

async fn caldav_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CalDavEventsQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, q.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ListCalDavEvents {
            start_utc: q.start_utc,
            end_utc: q.end_utc,
            limit: q.limit.unwrap_or(200),
        },
    )
    .await?
    {
        ResponseData::CalDavEvents {
            events,
            connected,
            host,
        } => Ok(Json(json!({
            "events": events,
            "connected": connected,
            "host": host,
        }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn caldav_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(&state.config.socket_path, Request::GetCalDavStatus).await? {
        ResponseData::CalDavStatus { status } => Ok(Json(json!({ "status": status }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn caldav_connection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<openapi_schemas::CalDavConnectionBody>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, None, &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::SetCalDavConnection {
            connection: body.connection,
        },
    )
    .await?
    {
        ResponseData::CalDavStatus { status } => Ok(Json(json!({ "status": status }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn caldav_push_event(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(message_id): AxumPath<String>,
    body: Option<Json<openapi_schemas::CalDavWriteBody>>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, None, &state.config.auth_token)?;
    let body = body.map(|Json(b)| b).unwrap_or_default();
    match ipc_request(
        &state.config.socket_path,
        Request::PushCalendarEventCalDav {
            message_id: parse_message_id(&message_id)?,
            dry_run: body.dry_run,
            force: body.force,
        },
    )
    .await?
    {
        ResponseData::CalDavWrite { result } => Ok(Json(json!({ "result": result }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn caldav_delete_event(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(message_id): AxumPath<String>,
    body: Option<Json<openapi_schemas::CalDavWriteBody>>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, None, &state.config.auth_token)?;
    let body = body.map(|Json(b)| b).unwrap_or_default();
    match ipc_request(
        &state.config.socket_path,
        Request::DeleteCalendarEventCalDav {
            message_id: parse_message_id(&message_id)?,
            dry_run: body.dry_run,
            force: body.force,
        },
    )
    .await?
    {
        ResponseData::CalDavWrite { result } => Ok(Json(json!({ "result": result }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(serde::Deserialize)]
struct DeliveriesQuery {
    token: Option<String>,
    filter: Option<String>,
    /// Omitted: every account.
    #[serde(default, alias = "account_id")]
    account: Option<String>,
}

async fn list_deliveries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<DeliveriesQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, q.token.as_deref(), &state.config.auth_token)?;
    let account_id = q.account.as_deref().map(parse_account_id).transpose()?;
    match ipc_request(
        &state.config.socket_path,
        Request::ListDeliveries {
            account_id,
            filter: q.filter,
        },
    )
    .await?
    {
        ResponseData::Deliveries { deliveries } => Ok(Json(json!({ "deliveries": deliveries }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn get_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(delivery_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::GetDelivery {
            delivery_id: parse_delivery_id(&delivery_id)?,
        },
    )
    .await?
    {
        ResponseData::Delivery { delivery } => Ok(Json(json!({ "delivery": delivery }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn resolve_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(delivery_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ResolveDelivery {
            delivery_id: parse_delivery_id(&delivery_id)?,
        },
    )
    .await?
    {
        ResponseData::Delivery { delivery } => Ok(Json(json!({ "delivery": delivery }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn dismiss_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(delivery_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::DismissDelivery {
            delivery_id: parse_delivery_id(&delivery_id)?,
        },
    )
    .await?
    {
        ResponseData::Ack => Ok(Json(json!({ "ok": true }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn reopen_delivery(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    AxumPath(delivery_id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ReopenDelivery {
            delivery_id: parse_delivery_id(&delivery_id)?,
        },
    )
    .await?
    {
        ResponseData::Delivery { delivery } => Ok(Json(json!({ "delivery": delivery }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(serde::Deserialize, utoipa::ToSchema)]
pub(crate) struct ScanDeliveriesRequest {
    since_days: Option<u32>,
    #[serde(default)]
    dry_run: bool,
}

async fn scan_deliveries(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(req): Json<ScanDeliveriesRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ScanDeliveries {
            account_id: None,
            since_days: req.since_days,
            dry_run: req.dry_run,
        },
    )
    .await?
    {
        ResponseData::DeliveryScan { summary } => Ok(Json(json!({ "summary": summary }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

fn parse_delivery_id(value: &str) -> Result<mxr_core::DeliveryId, BridgeError> {
    Uuid::parse_str(value)
        .map(mxr_core::DeliveryId::from_uuid)
        .map_err(|_| BridgeError::BadRequest(format!("invalid delivery id: {value}")))
}

async fn trigger_sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_request(
        &state.config.socket_path,
        Request::SyncNow {
            account_id: None,
            background: true,
        },
    )
    .await
}

async fn trigger_sync_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ensure_sync_all_protocol(&state.config.socket_path).await?;
    match ipc_request(&state.config.socket_path, Request::SyncAll).await? {
        ResponseData::SyncBatch { results } => Ok(Json(json!({ "results": results }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn preview_sync_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ensure_sync_all_protocol(&state.config.socket_path).await?;
    match ipc_request(&state.config.socket_path, Request::PreviewSyncAll).await? {
        ResponseData::SyncPlan { targets } => Ok(Json(json!({ "targets": targets }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn ensure_sync_all_protocol(socket_path: &Path) -> Result<(), BridgeError> {
    match ipc_request(socket_path, Request::GetStatus).await? {
        ResponseData::Status {
            protocol_version, ..
        } if protocol_version < mxr_protocol::IPC_PROTOCOL_VERSION => {
            Err(BridgeError::UnsupportedProtocol {
                required: mxr_protocol::IPC_PROTOCOL_VERSION,
                actual: protocol_version,
            })
        }
        ResponseData::Status { .. } => Ok(()),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn get_semantic_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(&state.config.socket_path, Request::GetSemanticStatus).await? {
        ResponseData::SemanticStatus { snapshot } => Ok(Json(json!({ "status": snapshot }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn get_llm_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(&state.config.socket_path, Request::GetLlmStatus).await? {
        ResponseData::LlmStatus { snapshot } => Ok(Json(json!({ "status": snapshot }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn get_llm_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(&state.config.socket_path, Request::GetLlmConfig).await? {
        ResponseData::LlmConfig { config } => Ok(Json(json!({ "config": config }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn update_llm_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(body): Json<LlmConfigRequest>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::UpdateLlmConfig {
            config: Box::new(body.into()),
        },
    )
    .await?
    {
        ResponseData::LlmConfig { config } => Ok(Json(json!({ "config": config }))),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

async fn trigger_semantic_reindex(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    ack_request(
        &state.config.socket_path,
        Request::ReindexSemantic { force: false },
    )
    .await
}

#[cfg(test)]
mod test_stream;
#[cfg(test)]
mod tests;

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct RuleTreatmentRequest {
    form: mxr_protocol::RuleFormData,
    preview_token: Option<String>,
}
async fn rule_treatment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<RuleTreatmentRequest>,
) -> Result<Json<mxr_protocol::RuleTreatmentPreviewData>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::RuleTreatment {
            form: request.form,
            preview_token: request.preview_token,
        },
    )
    .await?
    {
        ResponseData::RuleTreatmentResult { preview } => Ok(Json(preview)),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct RuleCategoriesRequest {
    form: mxr_protocol::RuleFormData,
    preview_token: Option<String>,
    #[serde(default)]
    delete: bool,
}
async fn rule_categories(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Json(request): Json<RuleCategoriesRequest>,
) -> Result<Json<mxr_protocol::RuleCategoriesPreviewData>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::RuleCategories {
            form: request.form,
            preview_token: request.preview_token,
            delete: request.delete,
        },
    )
    .await?
    {
        ResponseData::RuleCategoriesResult { preview } => Ok(Json(preview)),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}
#[derive(Deserialize)]
struct CategoryWhyQuery {
    message_id: mxr_core::MessageId,
    category_id: mxr_core::CategoryId,
}
async fn category_why(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(auth): Query<AuthQuery>,
    Query(query): Query<CategoryWhyQuery>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    ensure_authorized(&headers, auth.token.as_deref(), &state.config.auth_token)?;
    match ipc_request(
        &state.config.socket_path,
        Request::ExplainCategoryMembership {
            message_id: query.message_id,
            category_id: query.category_id,
        },
    )
    .await?
    {
        ResponseData::CategoryMembershipExplanation { explanation } => Ok(Json(explanation)),
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

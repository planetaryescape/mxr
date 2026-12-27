use super::*;

fn admin_router() -> Router<AppState> {
    Router::new()
        .route("/status", get(status))
        .route("/diagnostics", get(diagnostics))
        .route("/diagnostics/bug-report", get(generate_bug_report))
}

#[derive(Debug, Default, Deserialize)]
struct HealthQuery {
    nonce: Option<String>,
}

/// Liveness endpoint — unauthenticated. Surfaces just enough for clients
/// and orchestrators to verify the bridge is up and the protocol version
/// they expect, before they go acquire the bridge token.
async fn health(
    State(state): State<AppState>,
    Query(query): Query<HealthQuery>,
) -> Json<serde_json::Value> {
    let mut body = json!({
        "status": "ok",
        "service": "mxr-bridge",
        "protocol_version": mxr_protocol::IPC_PROTOCOL_VERSION,
        "min_protocol_version": mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION,
        "build_id": mxr_sdk::current_daemon_build_id(),
    });
    if let Some(nonce) = query.nonce.as_deref() {
        if platform::is_valid_proof_nonce(nonce) {
            body["proof"] = json!(platform::bridge_identity_proof(
                &state.config.auth_token,
                nonce
            ));
        }
    }
    Json(body)
}

/// Returns the SPA-relevant locale bundle for the daemon's active locale.
/// The SPA fetches this once at startup and caches in TanStack Query, so the
/// `InviteCard` and other components can render localized strings without
/// shipping translations in the JS bundle. To add a language, append a new
/// `Locale` to `mxr_core::i18n::AVAILABLE_LOCALES` and configure
/// `MXR_LOCALE`. The structure mirrors `InviteStrings`/`StatusStrings` from
/// `mxr_core::i18n`.
async fn i18n_bundle() -> Json<serde_json::Value> {
    let locale = mxr_core::i18n::DEFAULT_LOCALE;
    let i = locale.invite;
    let s = locale.status;
    Json(json!({
        "code": locale.code,
        "invite": {
            "card_title": i.card_title,
            "chip_label_accept": i.chip_label_accept,
            "chip_label_tentative": i.chip_label_tentative,
            "chip_label_decline": i.chip_label_decline,
            "state_label_accepted": i.state_label_accepted,
            "state_label_tentative": i.state_label_tentative,
            "state_label_declined": i.state_label_declined,
            "hint_change_response": i.hint_change_response,
            "hint_comment": i.hint_comment,
            "banner_cancelled": i.banner_cancelled,
            "banner_publish": i.banner_publish,
            "banner_parse_warning": i.banner_parse_warning,
            "banner_updated": i.banner_updated,
            "banner_counter": i.banner_counter,
        },
        "status": {
            "invite_pending_accept": s.invite_pending_accept,
            "invite_pending_tentative": s.invite_pending_tentative,
            "invite_pending_decline": s.invite_pending_decline,
            "invite_cancelled": s.invite_cancelled,
        }
    }))
}

/// Same-machine handshake. Returns the bridge token to callers whose
/// TCP peer is a loopback address, gated by `[bridge].auto_local_token`.
///
/// This is *not* a way around bearer auth in general. The endpoint
/// refuses if either:
///   - the operator has disabled it via `auto_local_token = false`, or
///   - the connecting peer's IP is not a loopback address.
///
/// In both refusal cases it returns 404, not 401/403, so cross-network
/// scanners cannot tell the endpoint exists.
async fn local_token_handshake(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
) -> Response {
    if !state.config.auto_local_token {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response();
    }
    if !middleware::is_local_token_origin_allowed(&headers, &state.config) {
        tracing::warn!(?peer, "local-token handshake refused: disallowed origin");
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response();
    }
    if !peer.ip().is_loopback() {
        tracing::debug!(?peer, "local-token handshake refused: non-loopback peer");
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response();
    }
    let Some(local_addr) = state.bound_local_addr else {
        tracing::warn!(
            ?peer,
            "local-token handshake refused: listener address unknown"
        );
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response();
    };
    let verifier = state.peer_verifier.clone();
    let same_user =
        tokio::task::spawn_blocking(move || verifier.verify_same_user(peer, local_addr))
            .await
            .unwrap_or(false);
    if !same_user {
        tracing::warn!(
            ?peer,
            ?local_addr,
            "local-token handshake refused: loopback peer uid mismatch"
        );
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response();
    }
    Json(json!({
        "token": state.config.auth_token,
        "source": "local-handshake",
    }))
    .into_response()
}

/// Routes under `/api/v1/mail/*` — read, search, mutate, sync, compose.
fn mail_router() -> Router<AppState> {
    Router::new()
        .route("/mailbox", get(mailbox))
        .route("/search", get(search))
        .route("/triage", get(triage))
        .route("/search/groups", get(search_groups))
        .route("/threads/{thread_id}", get(thread))
        .route("/threads/{thread_id}/export", get(export_thread))
        .route("/drafts", get(list_drafts))
        .route("/snoozed", get(list_snoozed))
        .route("/invites", get(list_invites))
        .route("/events", get(list_calendar_events))
        .route("/events/{message_id}/ics", get(export_calendar_ics))
        .route("/caldav", get(caldav_status).post(caldav_connection))
        .route("/caldav/events", get(caldav_events))
        .route("/events/{message_id}/caldav/push", post(caldav_push_event))
        .route(
            "/events/{message_id}/caldav/delete",
            post(caldav_delete_event),
        )
        .route("/deliveries", get(list_deliveries))
        .route("/deliveries/scan", post(scan_deliveries))
        .route("/deliveries/{delivery_id}", get(get_delivery))
        .route("/deliveries/{delivery_id}/resolve", post(resolve_delivery))
        .route("/deliveries/{delivery_id}/dismiss", post(dismiss_delivery))
        .route("/deliveries/{delivery_id}/reopen", post(reopen_delivery))
        .route("/sync", post(trigger_sync))
        .route("/sync/all", post(trigger_sync_all))
        .route("/sync/preview", post(preview_sync_all))
        .route("/mutations/archive", post(archive))
        .route("/mutations/trash", post(trash))
        .route("/mutations/spam", post(spam))
        .route("/mutations/star", post(star))
        .route("/mutations/read", post(mark_read))
        .route("/mutations/read-and-archive", post(mark_read_and_archive))
        .route("/mutations/labels", post(modify_labels))
        .route("/mutations/move", post(move_messages))
        .route("/mutations/route", post(route_messages))
        .route("/actions/snooze/presets", get(snooze_presets))
        .route("/actions/snooze", post(snooze))
        .route("/actions/unsubscribe", post(unsubscribe))
        .route("/actions/unsubscribe-purge", post(unsubscribe_purge))
        .route(
            "/actions/unsubscribe-preview/commit",
            post(commit_unsubscribe_preview),
        )
        .route("/actions/invite/reply", post(reply_to_invite))
        .route("/attachments/open", post(open_attachment))
        .route("/attachments/download", post(download_attachment))
        .route(
            "/attachments/transfer/metadata",
            post(attachment_transfer_metadata),
        )
        .route(
            "/attachments/transfer/chunk",
            post(attachment_transfer_chunk).get(attachment_transfer_chunk_get),
        )
        .route("/labels/create", post(create_label))
        .route("/labels/rename", post(rename_label))
        .route("/labels/delete", post(delete_label))
        .route("/categories/why", get(category_why))
        .route("/categories", get(list_categories).post(create_category))
        .route("/categories/name/preview", post(preview_category_name))
        .route("/categories/messages", get(list_category_messages))
        .route("/categories/memberships", post(get_category_memberships))
        .route("/categories/rename", post(rename_category))
        .route(
            "/categories/assignment/preview",
            post(preview_category_membership),
        )
        .route(
            "/categories/assignment/apply",
            post(apply_category_membership),
        )
        .route("/categories/delete", post(delete_category))
        .route("/categories/undo", post(undo_category_membership))
        .route("/compose/session", post(start_compose_session))
        .route("/compose/session/refresh", post(refresh_compose_session))
        .route("/compose/session/restore", post(restore_compose_session))
        .route("/compose/session/audience", post(set_compose_audience))
        .route("/compose/session/update", post(update_compose_session))
        .route("/compose/session/send", post(send_compose_session))
        .route(
            "/compose/session/safety-check",
            post(check_compose_session_safety),
        )
        .route(
            "/compose/session/collaborators",
            post(suggest_compose_collaborators),
        )
        .route("/compose/session/save", post(save_compose_session))
        .route("/compose/session/schedule", post(schedule_compose_session))
        .route(
            "/compose/session/attachment",
            post(upload_compose_attachment),
        )
        .route("/compose/session/discard", post(discard_compose_session))
}

/// Routes under `/api/v1/platform/*` — accounts, rules, saved searches,
/// subscriptions, semantic.
fn platform_router() -> Router<AppState> {
    Router::new()
        .route("/rules", get(rules))
        .route("/rules/treatment", post(rule_treatment))
        .route("/rules/categories", post(rule_categories))
        .route("/rules/detail", get(rule_detail))
        .route("/rules/form", get(rule_form))
        .route("/rules/history", get(rule_history))
        .route("/rules/dry-run", get(rule_dry_run))
        .route("/rules/upsert", post(upsert_rule))
        .route("/rules/upsert-form", post(upsert_rule_form))
        .route("/rules/delete", post(delete_rule))
        .route("/accounts", get(accounts))
        .route("/accounts/test", post(test_account))
        .route("/accounts/discover", post(discover_account_settings))
        .route("/apps", get(companion_apps))
        .route("/apps/install", post(install_companion_app))
        .route("/accounts/upsert", post(upsert_account))
        .route("/accounts/default", post(set_default_account))
        .route("/auth/sessions/start", post(start_auth_session))
        .route("/auth/sessions/{session_id}", get(get_auth_session))
        .route(
            "/auth/sessions/{session_id}/cancel",
            post(cancel_auth_session),
        )
        .route(
            "/auth/sessions/{session_id}/complete",
            post(complete_auth_session),
        )
        .route("/saved-searches/create", post(create_saved_search))
        .route("/saved-searches/update", post(update_saved_search))
        .route("/saved-searches/delete", post(delete_saved_search))
        .route("/subscriptions", get(list_subscriptions))
        .route("/llm/status", get(get_llm_status))
        .route("/llm/config", get(get_llm_config).post(update_llm_config))
        .route("/semantic/status", get(get_semantic_status))
        .route("/semantic/reindex", post(trigger_semantic_reindex))
}

/// Client-specific UI shaping. Per AGENTS.md the `client-specific` IPC
/// bucket is not part of the core mail surface, so this lives under its
/// own prefix.
fn client_router() -> Router<AppState> {
    Router::new().route("/shell", get(shell))
}

pub fn app(config: WebServerConfig) -> Router {
    app_with_state(AppState::new(config))
}

fn protected_v1_router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/i18n", get(i18n_bundle))
        .route("/changes", get(changes_routes::changes))
        .route("/events/stream", get(changes_routes::events_stream))
        .nest("/admin", routes_v6::extend_admin(admin_router()))
        .nest(
            "/mail",
            compose_assist_routes::extend_mail(assistant_routes::extend_mail(
                arrival_routes::extend_mail(updates_routes::extend_mail(
                    reading_routes::extend_mail(record_routes::extend_mail(
                        messages_routes::extend_mail(mode_routes::extend_mail(
                            todo_routes::extend_mail(place_routes::extend_mail(
                                promise_routes::extend_mail(thread_context_routes::extend_mail(
                                    time_routes::extend_mail(insight_routes::extend_mail(
                                        freshness_routes::extend_mail(routes_v6::extend_mail(
                                            mail_router(),
                                        )),
                                    )),
                                )),
                            )),
                        )),
                    )),
                )),
            )),
        )
        .nest(
            "/platform",
            keymap_routes::extend_platform(chime_routes::extend_platform(
                insight_routes::extend_platform(routes_v6::extend_platform(platform_router())),
            )),
        )
        .nest("/client", client_router())
        .route_layer(axum::middleware::from_fn_with_state(
            state,
            middleware::require_bridge_auth,
        ))
}

pub(super) fn native_api_with_state(state: AppState) -> Router {
    let v1 = protected_v1_router(state.clone()).with_state(state.clone());
    Router::new()
        .nest("/api/v1", v1)
        .layer(axum::middleware::from_fn_with_state(
            state,
            crate::workspace_owner::middleware,
        ))
        .layer(axum::middleware::from_fn(middleware::security_headers))
        .layer(tower_http::compression::CompressionLayer::new())
}

pub(super) fn app_with_state(state: AppState) -> Router {
    let config = &state.config;
    let cors = middleware::cors_layer(&config.cors_allowlist);
    let host_allowlist = std::sync::Arc::new(config.host_allowlist.clone());

    let public = Router::new()
        .route("/health", get(health))
        .route("/auth/local-token", get(local_token_handshake));

    let events = Router::new().route("/events", get(events)).route_layer(
        axum::middleware::from_fn_with_state(
            state.clone(),
            middleware::require_bridge_auth_with_query_token,
        ),
    );

    let protected = protected_v1_router(state.clone());

    let v1 = public
        .merge(events)
        .merge(protected)
        .with_state(state.clone());

    let docs_router = Router::new()
        .merge(
            SwaggerUi::new("/api/v1/docs")
                .config(utoipa_swagger_ui::Config::new(["/api/v1/openapi.json"])),
        )
        .route("/api/v1/openapi.json", get(openapi_json))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            middleware::require_bridge_auth,
        ));

    let router = Router::new().nest("/api/v1", v1).merge(docs_router);

    #[cfg(feature = "web-ui")]
    let router = router.merge(spa::router());

    router
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::workspace_owner::middleware,
        ))
        .layer(axum::middleware::from_fn(legacy::redirect_legacy_paths))
        .layer(axum::middleware::from_fn_with_state(
            host_allowlist,
            middleware::host_allowlist,
        ))
        .layer(cors)
        .layer(axum::middleware::from_fn(middleware::security_headers))
        .layer(tower_http::compression::CompressionLayer::new())
}

/// The OpenAPI document, built on its first request rather than with the
/// router. Building it takes about a second in a debug build, which every
/// bridge start paid before serving anything, and so did every bridge test,
/// each in its own process, whether or not it asked for the document.
async fn openapi_json() -> Response {
    let body = if let Some(json) = openapi::built_spec_json() {
        json.clone()
    } else {
        match tokio::task::spawn_blocking(openapi::cached_spec_json).await {
            Ok(json) => json.clone(),
            Err(error) => {
                tracing::error!(%error, "building the OpenAPI document failed");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
    };
    (
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body,
    )
        .into_response()
}

pub async fn serve(listener: TcpListener, config: WebServerConfig) -> std::io::Result<()> {
    let local_addr = listener.local_addr().ok();
    let state = AppState::with_local_addr(config, local_addr);
    axum::serve(
        listener,
        app_with_state(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}

pub async fn bind_and_serve(
    host: std::net::IpAddr,
    port: u16,
    config: WebServerConfig,
) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind((host, port)).await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        let _ = serve(listener, config).await;
    });
    Ok(addr)
}

/// Default bridge port. Chosen as a high unprivileged port that doesn't
/// clash with the common dev-server set (3000/5173/8000/8080/7777/4200).
/// Backwards-compat note: pre-launch the bridge defaulted to 7777; if
/// you're upgrading existing setups, your `[bridge].port` config wins.
pub const DEFAULT_BRIDGE_PORT: u16 = 42829;

/// How many ports to walk through when the configured one is in use.
/// Capped so a totally broken host (no free ports in a wide range) still
/// fails in finite time with a clear error.
pub const PORT_RETRY_ATTEMPTS: u16 = 32;

/// Attempt to bind a `TcpListener` to `host:port`. If the port is taken
/// and `retry` is true, increment by one and try again up to
/// `PORT_RETRY_ATTEMPTS` times.
///
/// Returns the bound listener (caller is responsible for serving it).
pub async fn bind_listener(
    host: std::net::IpAddr,
    port: u16,
    retry: bool,
) -> std::io::Result<TcpListener> {
    let mut candidate = port;
    let max = if retry {
        port.saturating_add(PORT_RETRY_ATTEMPTS)
    } else {
        port
    };
    loop {
        match TcpListener::bind((host, candidate)).await {
            Ok(listener) => return Ok(listener),
            Err(error) if retry && is_addr_in_use(&error) && candidate < max => {
                tracing::debug!(
                    "bridge port {candidate} in use, trying {next}",
                    next = candidate + 1
                );
                candidate += 1;
                continue;
            }
            Err(error) => return Err(error),
        }
    }
}

fn is_addr_in_use(error: &std::io::Error) -> bool {
    matches!(error.kind(), std::io::ErrorKind::AddrInUse)
}

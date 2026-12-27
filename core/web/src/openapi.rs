//! OpenAPI 3.1 surface for the mxr HTTP bridge.
//!
//! The Axum routes live in `lib.rs` and `routes_v6.rs`. The path inventory is
//! declared here so Swagger UI, the docs site, and generated clients see actual
//! endpoints instead of a schema-only OpenAPI document.

use crate::openapi_narrow::NarrowResponseDataVariants;
use crate::openapi_owner::WorkspaceOwnerHeader;
use crate::openapi_schemas::*;
use crate::request_types::{
    ComposeSessionAudienceRequest, ComposeSessionPathRequest, ComposeSessionResponse,
    ComposeSessionRestoreRequest, ComposeSessionScheduleRequest, ComposeSessionSendRequest,
    ComposeSessionStartRequest, ComposeSessionUpdateRequest, DiscardedComposeResponse,
    DraftConflictResponse, SavedDraftResponse, ScheduledComposeResponse,
};
use mxr_protocol::{
    DaemonEvent, MutationCommand, Request, Response, ResponseData, SequencedDaemonEvent,
};
use utoipa::{
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
    Modify, OpenApi,
};

/// Top-level OpenAPI document. Per-route `#[utoipa::path]` annotations get
/// folded in by `OpenApiRouter` when the bridge crate's router is constructed.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "mxr HTTP Bridge",
        description = "Local-first email daemon HTTP/WebSocket surface. \
                       Every mounted local `/api/v1` route is declared here with \
                       typed path/query parameters and request/response schemas. \
                       Routes under /api/v1/remote/ are served only by a remote \
                       host; the local bridge answers 404. \
                       All routes declared in this document except \
                       /api/v1/health and /api/v1/auth/local-token require a bearer \
                       token, read from the `bridge-token` file in the active \
                       profile's config directory (`~/Library/Application \
                       Support/mxr` on macOS, `$XDG_CONFIG_HOME/mxr` or \
                       `~/.config/mxr` on Linux). `[bridge].token_path` wins \
                       over `MXR_BRIDGE_TOKEN_PATH`, which wins over \
                       `MXR_CONFIG_DIR`.",
        license(name = "MIT OR Apache-2.0"),
        contact(name = "mxr", url = "https://mxr.sh")
    ),
    paths(
        health, remote_ready,
        access_overview, access_passkey_start, access_passkey_finish, access_passkey_rename, access_passkey_delete, access_qr,
        access_browser_approve, access_browser_reject, access_pairing_approve, access_pairing_reject, access_client_revoke, access_sign_out,
        local_token_handshake, i18n_bundle, openapi_json, swagger_ui, events_ws, events_stream, changes_poll, client_shell,
        admin_status, admin_diagnostics, admin_bug_report, admin_events, admin_events_count, admin_events_categories,
        admin_logs, admin_ping, admin_shutdown,
        admin_activity_list, admin_activity_count, admin_activity_stats, admin_activity_export,
        admin_activity_redact, admin_activity_prune, admin_activity_pause, admin_activity_resume,
        admin_activity_saved_list, admin_activity_saved_upsert, admin_activity_saved_get, admin_activity_saved_delete,
        mail_mailbox, mail_search, mail_triage, mail_search_groups, mail_thread, mail_thread_export,
        mail_invites, mail_calendar_events, mail_calendar_event_ics,
        mail_caldav_status, mail_caldav_connection, mail_caldav_events, mail_calendar_event_caldav_push, mail_calendar_event_caldav_delete,
        mail_deliveries, mail_delivery_get, mail_deliveries_scan,
        mail_delivery_resolve, mail_delivery_dismiss, mail_delivery_reopen,
        archive_workspace, archive_preview, archive_submit, archive_query,
        crate::selection_routes::preview_selection, crate::selection_routes::start_selection,
        recovery_status, recovery_activate, recovery_prepare,
        mail_drafts, mail_snoozed, mail_count, mail_jobs, mail_job_detail, mail_sync_status, mail_sync, mail_sync_all, mail_sync_preview,
        mutation_archive, mutation_trash, mutation_spam, mutation_star,
        mutation_read, mutation_read_archive, mutation_labels, mutation_move,
        mutation_route, mutation_undo, action_snooze_presets, action_snooze,
        action_unsubscribe, action_unsubscribe_purge, action_commit_unsubscribe_preview, action_invite_reply,
        attachment_open, attachment_download, attachment_transfer_metadata, attachment_transfer_chunk, attachment_transfer_chunk_get,
        label_create, label_rename, label_delete, mail_unsnooze_one,
        categories_list, categories_create, categories_messages, categories_memberships, categories_name_preview,
        categories_rename, categories_assignment_preview, categories_assignment_apply,
        categories_delete, categories_undo,
        reply_later_list, reply_later_set, reminders_set, reminders_cancel,
        scheduled_sends_list, scheduled_sends_create, scheduled_sends_cancel, snippets_list,
        snippets_set, snippets_delete, sender_profile, contacts_autocomplete, screener_queue,
        screener_decisions_list, screener_decisions_set,
        screener_decisions_clear, thread_summarize, mail_draft_compose,
        mail_draft_refine, mail_compose_models, mail_compose_assist, mail_compose_apply, mail_humanizer_score, mail_humanizer_rewrite,
        mail_relationship_profile, mail_relationship_rebuild, mail_relationships_rebuild, mail_commitments_list,
        mail_commitments_resolve, mail_commitments_reopen, mail_thread_briefing, mail_contacts_briefing, mail_contacts_expert,
        compose_session_start, compose_session_refresh, compose_session_restore, compose_session_audience,
        compose_session_update, compose_session_send, compose_session_safety_check,
        compose_session_collaborators, compose_session_save, compose_session_schedule,
        compose_session_attachment, compose_session_discard, rules_list, rule_detail, rule_form,
        rule_history, rule_dry_run, rule_upsert, rule_upsert_form, rule_delete, rule_treatment, rule_categories, category_why,
        saved_searches_list, saved_searches_create, saved_searches_delete, saved_searches_update,
        saved_searches_run, accounts_list, accounts_config, account_discover, companion_apps_list, companion_app_install, account_test,
        account_upsert, account_set_default, account_remove, account_disable, account_identity,
        account_addresses_list, account_addresses_add, account_addresses_remove,
        account_addresses_primary, auth_session_start, auth_session_get,
        auth_session_cancel, auth_session_complete, subscriptions_list,
        llm_status, llm_config_get, llm_config_update, notification_chimes_get,
        notification_chimes_update, platform_keymap_get, platform_keymap_update, semantic_status, semantic_reindex, semantic_enable,
        semantic_profile_install, semantic_profile_use, semantic_backfill, analytics_wrapped,
        analytics_storage_breakdown, analytics_largest_messages,
        analytics_stale_threads, analytics_contact_asymmetry,
        analytics_contact_decay, analytics_response_time,
        analytics_refresh_contacts, analytics_rebuild,
        mail_message_body, mail_message_html_images, mail_message_inline_image, mail_message_raw_headers,
        mail_message_set_flags, mail_export_search, mail_drafts_orphaned_list,
        mail_drafts_sync_status_list, mail_draft_sync_status, mail_draft_retry_sync,
        mail_draft_resolve_conflict,
        mail_drafts_save_local, mail_drafts_reset_orphan, mail_drafts_send_stored, mail_send_outcome, mail_recover_send_outcome,
        mail_drafts_delete_stored, mail_signatures_list, mail_signatures_upsert,
        mail_signature_defaults_list, mail_signature_default_set,
        mail_signature_default_clear, mail_signature_resolve, mail_signatures_delete,
        platform_accounts_authorize, platform_accounts_repair, platform_voice_get,
        platform_voice_rebuild, mail_mutation_jobs, mail_owed, mail_desk, mail_desk_dismiss, mail_desk_restore, mail_desk_done, mail_desk_later, mail_whois,
        mail_send_time, mail_archive_ask, saved_searches_unread_counts,
        analytics_cadence_drift, cadence_watch_list, cadence_watch, cadence_unwatch,
        mail_time_resolve, mail_thread_context, mail_thread_gist, mail_thread_gists, mail_thread_previews,
        compose_session_promises, mail_commitments_record,
        mail_place_list, mail_place_sweep, mail_message_kind, mail_messages_pin,
        mail_sender_kind, mail_todos_runway, mail_todos_create, mail_todos_in_state,
        mail_todo_get, mail_todo_payment_details, mail_todos_state, mail_todo_correct, mail_todo_undo_correction, mail_todo_resolve, mail_todo_schedule, mail_todo_edit,
        mail_microsoft_todo_status, mail_microsoft_todo_link, mail_microsoft_todo_sync,
        mail_todos_catchup_get, mail_todos_catchup_set, mail_mode_guide, mail_hint_seen, mail_row_seen,
        mail_classify_report, mail_now, mail_now_breakthroughs_dismiss, mail_rail, mail_codes, mail_freshness, mail_mode_membership_get, mail_mode_membership_post, mail_mode_done,
        mail_people, mail_people_page, mail_people_ack, mail_people_merge, mail_people_split,
        mail_people_merge_suggestions,
        mail_records_ledger, mail_records_answer, mail_records_subscriptions, mail_record_get, mail_record_field,
        mail_records_dismiss, mail_records_file, mail_records_sender, mail_records_export,
        mail_reading_edition, mail_reading_item, mail_reading_later, mail_reading_engagement,
        mail_reading_article, mail_reading_highlights_get, mail_reading_highlights_post,
        mail_reading_highlight_note, mail_reading_highlight_remove,
        mail_reading_sources, mail_reading_marginalia_get, mail_reading_marginalia_post,
        mail_reading_marginalia_send, mail_reading_marginalia_sync,
        mail_assistant_availability, mail_assistant_list, mail_assistant_send,
        mail_assistant_get, mail_assistant_step_rows, mail_assistant_decide, mail_assistant_cancel, mail_assistant_delete,
        mail_assistant_auto_approve,
        mail_assistant_models,
        mail_assistant_set_model,
        mail_updates_digest, mail_updates_let_go, mail_updates_source,
        mail_arrivals, mail_arrivals_list, mail_arrivals_modes, mail_message_move,
        mail_move_undo, mail_corrections
    ),
    components(schemas(
        crate::request_types::MailboxLensKind,
        crate::request_types::AcceptedComposeDraft,
        crate::request_types::RecoveredComposeSession,
        crate::routes_v6::ContactSuggestion,
        crate::routes_v6::ContactsAutocompleteResponse,
        Request,
        Response,
        ResponseData,
        DaemonEvent,
        SequencedDaemonEvent,
        crate::changes_routes::ChangesResponse,
        MutationCommand,
        SweepPlaceBody,
        PinMessagesBody,
        DeskDoneBody,
        DeskLaterBody,
        ThreadGistsBody,
        SenderKindBody,
        crate::todo_routes::TodoStateBody,
        crate::todo_routes::TodoCorrectionBody,
        crate::todo_routes::TodoCorrectionUndoBody,
        crate::todo_routes::TodoResolutionBody,
        crate::todo_routes::TodoScheduleBody,
        crate::todo_routes::TodoEditBody,
        crate::todo_routes::TodoCreateBody,
        crate::todo_routes::TodoCatchupBody,
        crate::mode_routes::HintSeenBody,
        crate::mode_routes::ModeMembershipBody,
        crate::thread_context_routes::ThreadPreviewsBody,
        crate::mode_routes::ModeDoneBody,
        crate::messages_routes::AckBody,
        crate::messages_routes::MergeBody,
        crate::messages_routes::SplitBody,
        crate::record_routes::RecordFieldBody,
        crate::record_routes::RecordDismissBody,
        crate::record_routes::RecordFileBody,
        crate::record_routes::RecordSenderBody,
        crate::record_routes::RecordExportBody,
        crate::reading_routes::ReadingLaterBody,
        crate::reading_routes::ReadingEngagementBody,
        crate::reading_routes::ReadingArticleBody,
        crate::reading_routes::ReadingHighlightBody,
        crate::reading_routes::ReadingHighlightNoteBody,
        crate::reading_routes::ReadingHighlightRemoveBody,
        crate::reading_routes::ReadingSourceBody,
        crate::reading_routes::MarginaliaConnectionBody,
        crate::reading_routes::MarginaliaSendBody,
        crate::assistant_routes::AssistantSendBody,
        crate::assistant_routes::AssistantDecideBody,
        crate::assistant_routes::AssistantDeleteBody,
        crate::assistant_routes::AssistantAutoApproveBody,
        crate::assistant_routes::AssistantModelBody,
        crate::reading_routes::MarginaliaSyncBody,
        crate::updates_routes::UpdatesLetGoBody,
        crate::updates_routes::UpdateSourceBody,
        crate::routes_v6::SetAccountIdentityBody,
        crate::routes_v6::ResolveDraftConflictBody,
        mxr_core::DraftSyncState,
        mxr_core::DraftConflictSnapshot,
        mxr_core::DraftConflictResolution,
        mxr_core::DraftSyncInfo,
        crate::arrival_routes::ArrivalModesBody,
        crate::arrival_routes::MoveBody,
        HealthResponse,
        RemoteReadyResponse,
        RemoteAccessOverviewResponse,
        RemotePasskeyStartResponse,
        RemotePasskeyResponse,
        RemoteQrTicketResponse,
        RemoteBrowserApprovalResponse,
        RemoteDevicePairingResponse,
        RemoteDeviceClientResponse,
        crate::remote_passkey::PasskeyRegisterFinish,
        crate::remote_passkey::RenamePasskeyBody,
        LocalTokenResponse,
        I18nBundleResponse,
        I18nInviteStrings,
        I18nStatusStrings,
        OkResponse,
        MutationAckResponse,
        PongResponse,
        ShutdownResponse,
        AdminStatusResponse,
        ClientShellResponse,
        ShellHeaderView,
        SidebarView,
        SidebarSectionView,
        SidebarItemView,
        SidebarLensView,
        DiagnosticsResponse,
        ContentResponse,
        DeliveriesResponse,
        DeliveryResponse,
        InvitesResponse,
        CalendarEventsResponse,
        CalendarIcsResponse,
        CalDavConnectionBody,
        CalDavWriteBody,
        CalDavStatusResponse,
        CalDavEventsResponse,
        CalDavWriteResponse,
        mxr_protocol::CalendarEventData,
        mxr_protocol::CalDavConnectionData,
        mxr_protocol::CalDavEventData,
        mxr_protocol::CalDavStatusData,
        mxr_protocol::CalDavWriteData,
        DeliveryScanResponse,
        SearchGroupsResponse,
        DraftsListResponse,
        DraftSummaryView,
        SnoozedListResponse,
        SnoozedSummaryView,
        SyncAllResponse,
        SyncPreviewResponse,
        SnoozePresetsResponse,
        SnoozePresetView,
        SnoozeResponse,
        UnsubscribeResponse,
        UnsubscribePurgeResponse,
        InviteReplyResponse,
        AttachmentFileResponse,
        LabelMutationResponse,
        SavedSearchMutationResponse,
        SubscriptionsListResponse,
        SubscriptionSummaryView,
        LlmStatusResponse,
        LlmConfigResponse,
        SemanticStatusResponse,
        RulesListResponse,
        RuleView,
        RuleListItemView,
        RuleHistoryEntryView,
        RuleDryRunMatchView,
        RuleDryRunResultView,
        CategorySourceView,
        CategoryWhyResponse,
        RuleObjectResponse,
        RuleFormResponse,
        RuleHistoryResponse,
        RuleDryRunResponse,
        AccountsListResponse,
        AccountOperationResponse,
        AccountDiscoveryResponse,
        CompanionAppsResponse,
        AuthSessionResponse,
        CollaboratorSuggestionsResponse,
        ComposeSessionSendResponse,
        ComposeSafetyReportResponse,
        ScheduledSendsResponse,
        JobStartedResponse,
    )),
    modifiers(&BearerSecurity, &NarrowResponseDataVariants, &WorkspaceOwnerHeader),
    security(("bearer" = []))
)]
pub struct ApiDoc;

#[utoipa::path(
    get,
    path = "/api/v1/health",
    summary = "Unauthenticated bridge liveness probe",
    security(),
    params(
        ("nonce" = Option<String>, Query, description = "Optional 16-128 char proof nonce; when valid, includes HMAC-SHA256 `proof`")
    ),
    responses((
        status = 200,
        description = "Bridge is up. Returns status, service, protocol versions, build_id, and optional proof",
        body = HealthResponse
    ))
)]
#[allow(dead_code)]
fn health() {}

#[utoipa::path(
    get,
    path = "/api/v1/remote/ready",
    summary = "Identity, grants and state of a paired remote host",
    description = "Served only by a remote mxr host, never by the local bridge. \
                   Send `Authorization: Bearer <client_id>:<mail_secret>`.",
    responses(
        (status = 200, description = "The host answered for this paired client", body = RemoteReadyResponse),
        (status = 401, description = "The pairing is unknown, revoked or expired"),
        (status = 404, description = "This is the local bridge, or a host without the route")
    )
)]
#[allow(dead_code)]
fn remote_ready() {}

const REMOTE_ONLY: &str =
    "Served only by a remote mxr host with browser sign-in, never by the local bridge.";

#[utoipa::path(
    get,
    path = "/api/v1/remote/access/overview",
    summary = "Passkeys, pending approvals and paired devices of a remote host",
    description = REMOTE_ONLY,
    responses(
        (status = 200, description = "Remote access overview", body = RemoteAccessOverviewResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_overview() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/passkeys/start",
    summary = "Start passkey registration",
    description = REMOTE_ONLY,
    responses(
        (status = 200, description = "Passkey registration challenge", body = RemotePasskeyStartResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_passkey_start() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/passkeys/finish",
    summary = "Save the passkey that the browser created",
    description = REMOTE_ONLY,
    request_body = crate::remote_passkey::PasskeyRegisterFinish,
    responses(
        (status = 201, description = "Saved passkey", body = RemotePasskeyResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_passkey_finish() {}

#[utoipa::path(
    put,
    path = "/api/v1/remote/access/passkeys/{id}",
    summary = "Rename a passkey",
    description = REMOTE_ONLY,
    params(("id" = String, Path)),
    request_body = crate::remote_passkey::RenamePasskeyBody,
    responses(
        (status = 200, description = "Renamed passkey", body = RemotePasskeyResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_passkey_rename() {}

#[utoipa::path(
    delete,
    path = "/api/v1/remote/access/passkeys/{id}",
    summary = "Delete a passkey",
    description = REMOTE_ONLY,
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "Passkey deleted", body = OkResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_passkey_delete() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/qr",
    summary = "Create a QR sign-in link",
    description = REMOTE_ONLY,
    responses(
        (status = 200, description = "QR sign-in ticket", body = RemoteQrTicketResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_qr() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/browser-approvals/{id}/approve",
    summary = "Approve a browser sign-in",
    description = REMOTE_ONLY,
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "Approved browser sign-in", body = RemoteBrowserApprovalResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_browser_approve() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/browser-approvals/{id}/reject",
    summary = "Reject a browser sign-in",
    description = REMOTE_ONLY,
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "Browser sign-in rejected", body = OkResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_browser_reject() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/pairings/{id}/approve",
    summary = "Approve a device pairing",
    description = REMOTE_ONLY,
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "Approved device pairing", body = RemoteDevicePairingResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_pairing_approve() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/pairings/{id}/reject",
    summary = "Reject a device pairing",
    description = REMOTE_ONLY,
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "Device pairing rejected", body = OkResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_pairing_reject() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/clients/{id}/revoke",
    summary = "Revoke a paired device",
    description = REMOTE_ONLY,
    params(("id" = String, Path)),
    responses(
        (status = 200, description = "Revoked device client", body = RemoteDeviceClientResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_client_revoke() {}

#[utoipa::path(
    post,
    path = "/api/v1/remote/access/sign-out",
    summary = "End this browser session",
    description = REMOTE_ONLY,
    responses(
        (status = 200, description = "Browser session ended", body = OkResponse),
        (status = 401, description = "Sign in again")
    )
)]
#[allow(dead_code)]
fn access_sign_out() {}

#[utoipa::path(
    get,
    path = "/api/v1/auth/local-token",
    summary = "Same-machine loopback bridge token handshake",
    security(),
    responses(
        (status = 200, description = "Bridge bearer token for same-UID loopback caller", body = LocalTokenResponse),
        (status = 404, description = "Handshake disabled, disallowed origin, or non-matching peer")
    )
)]
#[allow(dead_code)]
fn local_token_handshake() {}

#[utoipa::path(
    get,
    path = "/api/v1/i18n",
    summary = "Active locale UI strings for the web app",
    responses(
        (status = 200, description = "Locale string bundle", body = I18nBundleResponse),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn i18n_bundle() {}

#[utoipa::path(
    get,
    path = "/api/v1/openapi.json",
    summary = "OpenAPI 3.1 document",
    responses(
        (status = 200, description = "OpenAPI 3.1 JSON document", body = serde_json::Value),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn openapi_json() {}

#[utoipa::path(
    get,
    path = "/api/v1/docs",
    summary = "Swagger UI",
    responses(
        (status = 200, description = "Swagger UI HTML page", content_type = "text/html", body = String),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn swagger_ui() {}

#[utoipa::path(
    get,
    path = "/api/v1/events",
    summary = "WebSocket daemon event stream",
    params(
        ("token" = Option<String>, Query, description = "Optional bridge token fallback for WebSocket clients")
    ),
    responses(
        (status = 200, description = "Upgrades to WebSocket carrying DaemonEvent JSON frames", body = DaemonEvent),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn events_ws() {}

#[utoipa::path(
    get,
    path = "/api/v1/events/stream",
    summary = "Server-Sent Events daemon event stream with Last-Event-ID replay",
    params(
        ("since" = Option<String>, Query, description = "Optional fallback cursor when Last-Event-ID header is not sent")
    ),
    responses(
        (status = 200, description = "text/event-stream of daemon events, reset notices, and keepalive comments", content_type = "text/event-stream", body = String),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn events_stream() {}
#[utoipa::path(
    get,
    path = "/api/v1/changes",
    summary = "Monotonic boot_id:seq change cursor poll",
    params(
        ("since" = Option<String>, Query, description = "Last seen boot_id:seq cursor"),
        ("limit" = Option<u32>, Query, description = "Maximum events to return (default 256, max 1024)")
    ),
    responses(
        (status = 200, description = "Sequenced daemon events since cursor or reset_required signal", body = crate::changes_routes::ChangesResponse),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn changes_poll() {}
#[utoipa::path(get, path = "/api/v1/client/shell", summary = "Client shell manifest",
    responses((status = 200, description = "Shell header and sidebar sections", body = ClientShellResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn client_shell() {}

#[utoipa::path(get, path = "/api/v1/admin/status", summary = "Daemon status snapshot",
    responses((status = 200, description = "Daemon and bridge capability status", body = AdminStatusResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_status() {}

#[utoipa::path(get, path = "/api/v1/admin/diagnostics", summary = "Diagnostics report",
    responses((status = 200, description = "Doctor diagnostics report", body = DiagnosticsResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_diagnostics() {}

#[utoipa::path(get, path = "/api/v1/admin/diagnostics/bug-report", summary = "Sanitized bug report",
    responses((status = 200, description = "Sanitized bug report Markdown", body = ContentResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_bug_report() {}

#[utoipa::path(get, path = "/api/v1/admin/events", summary = "Persisted daemon events",
    params(
        ("limit" = Option<u32>, Query),
        ("level" = Option<String>, Query),
        ("category" = Option<String>, Query),
        ("category_prefix" = Option<String>, Query),
        ("since" = Option<i64>, Query),
        ("until" = Option<i64>, Query),
        ("search" = Option<String>, Query),
        ("offset" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `Events` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_events() {}

#[utoipa::path(get, path = "/api/v1/admin/events/count", summary = "Count persisted daemon events",
    params(
        ("level" = Option<String>, Query),
        ("category" = Option<String>, Query),
        ("category_prefix" = Option<String>, Query),
        ("since" = Option<i64>, Query),
        ("until" = Option<i64>, Query),
        ("search" = Option<String>, Query)
    ),
    responses((status = 200, description = "The `EventCount` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_events_count() {}

#[utoipa::path(get, path = "/api/v1/admin/events/categories", summary = "List daemon event categories",
    responses((status = 200, description = "The `EventCategories` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_events_categories() {}

#[utoipa::path(get, path = "/api/v1/admin/logs", summary = "Recent daemon logs",
    params(
        ("limit" = Option<u32>, Query),
        ("level" = Option<String>, Query),
        ("search" = Option<String>, Query)
    ),
    responses((status = 200, description = "The `Logs` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_logs() {}

#[utoipa::path(post, path = "/api/v1/admin/ping", summary = "Bridge round-trip ping",
    responses((status = 200, description = "Daemon ping reply", body = PongResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_ping() {}

#[utoipa::path(post, path = "/api/v1/admin/shutdown", summary = "Request daemon shutdown",
    responses((status = 200, description = "Shutdown scheduled", body = ShutdownResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_shutdown() {}

#[utoipa::path(get, path = "/api/v1/admin/activity", summary = "List recorded activity log entries",
    params(
        ("since" = Option<i64>, Query),
        ("until" = Option<i64>, Query),
        ("account" = Option<String>, Query),
        ("source" = Option<Vec<String>>, Query),
        ("action" = Option<Vec<String>>, Query),
        ("prefix" = Option<String>, Query),
        ("target_kind" = Option<String>, Query),
        ("target_id" = Option<String>, Query),
        ("tier" = Option<Vec<String>>, Query),
        ("query" = Option<String>, Query),
        ("include_redacted" = Option<bool>, Query),
        ("limit" = Option<u32>, Query),
        ("cursor" = Option<String>, Query)
    ),
    responses((status = 200, description = "The `ActivityList` variant", body = ResponseData),
              (status = 400, description = "Invalid filter parameter"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_list() {}

#[utoipa::path(get, path = "/api/v1/admin/activity/count", summary = "Count recorded activity log entries",
    params(
        ("since" = Option<i64>, Query),
        ("until" = Option<i64>, Query),
        ("account" = Option<String>, Query),
        ("source" = Option<Vec<String>>, Query),
        ("action" = Option<Vec<String>>, Query),
        ("prefix" = Option<String>, Query),
        ("target_kind" = Option<String>, Query),
        ("target_id" = Option<String>, Query),
        ("tier" = Option<Vec<String>>, Query),
        ("query" = Option<String>, Query),
        ("include_redacted" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `ActivityCount` variant", body = ResponseData),
              (status = 400, description = "Invalid filter parameter"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_count() {}

#[utoipa::path(get, path = "/api/v1/admin/activity/stats", summary = "Aggregate activity log statistics",
    params(
        ("since" = i64, Query),
        ("until" = i64, Query),
        ("group_by" = String, Query, description = "action, day, source, target_kind, or hour")
    ),
    responses((status = 200, description = "The `ActivityStats` variant", body = ResponseData),
              (status = 400, description = "Invalid group_by"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_stats() {}

#[utoipa::path(post, path = "/api/v1/admin/activity/export", summary = "Export activity log entries",
    request_body = crate::routes_v6::ExportActivityBody,
    responses((status = 200, description = "The `ActivityExport` variant", body = ResponseData),
              (status = 400, description = "Invalid export format"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_export() {}

#[utoipa::path(post, path = "/api/v1/admin/activity/redact", summary = "Redact activity log entries",
    request_body = crate::routes_v6::RedactBody,
    responses((status = 200, description = "The `ActivityRedacted` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_redact() {}

#[utoipa::path(post, path = "/api/v1/admin/activity/prune", summary = "Prune old activity log entries",
    request_body = crate::routes_v6::PruneBody,
    responses((status = 200, description = "The `ActivityPruned` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_prune() {}

#[utoipa::path(post, path = "/api/v1/admin/activity/pause", summary = "Pause activity logging",
    request_body = crate::routes_v6::PauseBody,
    responses((status = 200, description = "The `ActivityPaused` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_pause() {}

#[utoipa::path(post, path = "/api/v1/admin/activity/resume", summary = "Resume activity logging",
    request_body = crate::routes_v6::ResumeBody,
    responses((status = 200, description = "The `ActivityResumed` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_resume() {}

#[utoipa::path(get, path = "/api/v1/admin/activity/saved", summary = "List saved activity filters",
    responses((status = 200, description = "The `SavedActivityFilters` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_saved_list() {}

#[utoipa::path(post, path = "/api/v1/admin/activity/saved", summary = "Create or update a saved activity filter",
    request_body = crate::routes_v6::UpsertSavedBody,
    responses((status = 200, description = "The `SavedActivityFilter` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_saved_upsert() {}

#[utoipa::path(get, path = "/api/v1/admin/activity/saved/{slug}", summary = "Get a saved activity filter",
    params(("slug" = String, Path)),
    responses((status = 200, description = "The `SavedActivityFilter` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_saved_get() {}

#[utoipa::path(delete, path = "/api/v1/admin/activity/saved/{slug}", summary = "Delete a saved activity filter",
    params(("slug" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn admin_activity_saved_delete() {}

#[utoipa::path(get, path = "/api/v1/mail/mailbox", summary = "Mailbox view",
    params(
        ("lens_kind" = Option<crate::request_types::MailboxLensKind>, Query),
        ("view" = Option<crate::request_types::MailboxView>, Query),
        ("limit" = Option<u32>, Query),
        ("offset" = Option<u32>, Query),
        ("label_id" = Option<String>, Query),
        ("category_id" = Option<String>, Query),
        ("saved_search" = Option<String>, Query),
        ("sender_email" = Option<String>, Query),
        ("account" = Option<String>, Query)
    ),
    responses((status = 200, description = "Mailbox view", body = crate::mail_views::MailboxResponse),
              (status = 400, description = "Invalid request"), (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_mailbox() {}
#[utoipa::path(get, path = "/api/v1/mail/search", summary = "Run a mail search",
    params(
        ("q" = Option<String>, Query),
        ("limit" = Option<u32>, Query),
        ("offset" = Option<u32>, Query),
        ("mode" = Option<mxr_core::SearchMode>, Query),
        ("scope" = Option<String>, Query),
        ("sort" = Option<String>, Query),
        ("explain" = Option<bool>, Query),
        ("verdict" = Option<String>, Query),
        ("account" = Option<String>, Query)
    ),
    responses((status = 200, description = "Run a mail search", body = crate::mail_views::SearchPage),
              (status = 400, description = "Invalid request"), (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_search() {}
#[utoipa::path(get, path = "/api/v1/mail/triage", summary = "Triage mail view",
    params(
        ("q" = Option<String>, Query),
        ("limit" = Option<u32>, Query),
        ("offset" = Option<u32>, Query),
        ("mode" = Option<mxr_core::SearchMode>, Query),
        ("sort" = Option<String>, Query),
        ("verdict" = Option<String>, Query),
        ("account" = Option<String>, Query)
    ),
    responses((status = 200, description = "Triage search page", body = crate::mail_views::SearchPage),
              (status = 400, description = "Invalid request"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_triage() {}

#[utoipa::path(get, path = "/api/v1/mail/search/groups", summary = "Group a mail search result set",
    params(
        ("q" = Option<String>, Query),
        ("limit" = Option<u32>, Query),
        ("mode" = Option<mxr_core::SearchMode>, Query),
        ("group_by" = Option<mxr_protocol::SearchAggregationGroupBy>, Query),
        ("account" = Option<String>, Query)
    ),
    responses((status = 200, description = "Grouped search aggregation rows", body = SearchGroupsResponse),
              (status = 400, description = "Invalid request"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_search_groups() {}
#[utoipa::path(get, path = "/api/v1/mail/threads/{thread_id}", summary = "Read a thread",
    params(
        ("thread_id" = String, Path),
        ("limit" = Option<u32>, Query),
        ("before" = Option<String>, Query),
        ("after" = Option<String>, Query),
        ("focus" = Option<String>, Query)
    ),
    responses((status = 200, description = "Read a thread", body = crate::mail_views::ThreadResponse),
              (status = 400, description = "Invalid request"), (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_thread() {}
#[utoipa::path(get, path = "/api/v1/mail/threads/{thread_id}/export", summary = "Export a thread",
    params(("thread_id" = String, Path)),
    responses((status = 200, description = "Thread exported as Markdown in JSON", body = ContentResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_thread_export() {}

#[utoipa::path(get, path = "/api/v1/mail/invites", summary = "List detected calendar invites",
    params(
        ("limit" = Option<u32>, Query),
        ("account" = Option<String>, Query)
    ),
    responses((status = 200, description = "Detected calendar invites", body = InvitesResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_invites() {}

#[utoipa::path(get, path = "/api/v1/mail/events", summary = "List detected calendar events across all sources",
    params(
        ("limit" = Option<u32>, Query),
        ("account" = Option<String>, Query),
        ("since_utc" = Option<i64>, Query)
    ),
    responses((status = 200, description = "Detected calendar events", body = CalendarEventsResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_calendar_events() {}

#[utoipa::path(get, path = "/api/v1/mail/events/{message_id}/ics", summary = "Export RFC 5545 iCalendar payload for a message event",
    params(("message_id" = String, Path)),
    responses((status = 200, description = "RFC 5545 iCalendar payload and filename", body = CalendarIcsResponse),
              (status = 401, description = "Missing or invalid bridge token"),
              (status = 404, description = "Calendar event not found")))]
#[allow(dead_code)]
fn mail_calendar_event_ics() {}

#[utoipa::path(get, path = "/api/v1/mail/caldav", summary = "Check whether opt-in CalDAV calendar write-back is connected",
    responses((status = 200, description = "CalDAV connection status", body = CalDavStatusResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_caldav_status() {}

#[utoipa::path(get, path = "/api/v1/mail/caldav/events", summary = "List events from the connected CalDAV calendar within a date window",
    params(("start_utc" = Option<i64>, Query, description = "Window start as Unix epoch seconds (default: 60 days ago)"),
           ("end_utc" = Option<i64>, Query, description = "Window end as Unix epoch seconds (default: 180 days ahead)"),
           ("limit" = Option<u32>, Query, description = "Maximum events to return (default 200, max 500)")),
    responses((status = 200, description = "Events fetched from the connected CalDAV calendar", body = CalDavEventsResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_caldav_events() {}

#[utoipa::path(post, path = "/api/v1/mail/caldav", summary = "Connect an opt-in CalDAV calendar collection (verified first) or disconnect with null",
    request_body = CalDavConnectionBody,
    responses((status = 200, description = "Updated CalDAV connection status", body = CalDavStatusResponse),
              (status = 401, description = "Missing or invalid bridge token"),
              (status = 422, description = "Invalid CalDAV URL or credentials")))]
#[allow(dead_code)]
fn mail_caldav_connection() {}

#[utoipa::path(post, path = "/api/v1/mail/events/{message_id}/caldav/push", summary = "Preview or push a detected calendar event to the configured CalDAV calendar",
    params(("message_id" = String, Path)),
    request_body(content = Option<CalDavWriteBody>, description = "Optional dry_run and force flags"),
    responses((status = 200, description = "CalDAV push preview or write receipt", body = CalDavWriteResponse),
              (status = 401, description = "Missing or invalid bridge token"),
              (status = 404, description = "Calendar event not found"),
              (status = 409, description = "CalDAV ETag conflict; retry with force to overwrite")))]
#[allow(dead_code)]
fn mail_calendar_event_caldav_push() {}

#[utoipa::path(post, path = "/api/v1/mail/events/{message_id}/caldav/delete", summary = "Preview or delete a previously pushed calendar event from the configured CalDAV calendar",
    params(("message_id" = String, Path)),
    request_body(content = Option<CalDavWriteBody>, description = "Optional dry_run and force flags"),
    responses((status = 200, description = "CalDAV delete preview or receipt", body = CalDavWriteResponse),
              (status = 401, description = "Missing or invalid bridge token"),
              (status = 404, description = "Calendar event not found"),
              (status = 409, description = "CalDAV ETag conflict; retry with force to delete")))]
#[allow(dead_code)]
fn mail_calendar_event_caldav_delete() {}

#[utoipa::path(get, path = "/api/v1/mail/deliveries", summary = "List tracked deliveries",
    params(
        ("filter" = Option<String>, Query, description = "active, delivered, all, or dismissed"),
        ("account" = Option<String>, Query)
    ),
    responses((status = 200, description = "Tracked deliveries", body = DeliveriesResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_deliveries() {}

#[utoipa::path(get, path = "/api/v1/mail/deliveries/{delivery_id}", summary = "Get one tracked delivery",
    params(("delivery_id" = String, Path)),
    responses((status = 200, description = "Tracked delivery details", body = DeliveryResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_delivery_get() {}

#[utoipa::path(post, path = "/api/v1/mail/deliveries/scan", summary = "Backfill scan for deliveries",
    request_body = crate::ScanDeliveriesRequest,
    responses((status = 200, description = "Delivery scan summary", body = DeliveryScanResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_deliveries_scan() {}

#[utoipa::path(post, path = "/api/v1/mail/deliveries/{delivery_id}/resolve", summary = "Mark a delivery resolved",
    params(("delivery_id" = String, Path)),
    responses((status = 200, description = "Updated delivery", body = DeliveryResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_delivery_resolve() {}

#[utoipa::path(post, path = "/api/v1/mail/deliveries/{delivery_id}/dismiss", summary = "Dismiss a delivery",
    params(("delivery_id" = String, Path)),
    responses((status = 200, description = "Delivery dismissed", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_delivery_dismiss() {}

#[utoipa::path(post, path = "/api/v1/mail/deliveries/{delivery_id}/reopen", summary = "Reopen a dismissed or resolved delivery",
    params(("delivery_id" = String, Path)),
    responses((status = 200, description = "Reopened delivery", body = DeliveryResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_delivery_reopen() {}

#[utoipa::path(get, path = "/api/v1/mail/drafts", summary = "List drafts",
    responses((status = 200, description = "Saved drafts", body = DraftsListResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_drafts() {}

#[utoipa::path(get, path = "/api/v1/mail/snoozed", summary = "List snoozed messages",
    responses((status = 200, description = "Snoozed messages", body = SnoozedListResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_snoozed() {}

#[utoipa::path(get, path = "/api/v1/mail/count", summary = "Count matching messages",
    params(
        ("query" = String, Query),
        ("mode" = Option<String>, Query, description = "lexical, hybrid, or semantic")
    ),
    responses((status = 200, description = "The `Count` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_count() {}

#[utoipa::path(post, path = "/api/v1/mail/mutation-jobs", summary = "Start a mutation as a background job",
    request_body = crate::routes_v6::StartMutationJobBody,
    responses((status = 200, description = "Started background mutation job", body = JobStartedResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_mutation_jobs() {}

#[utoipa::path(get, path = "/api/v1/mail/jobs", summary = "List background jobs",
    responses((status = 200, description = "The `Jobs` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_jobs() {}
#[utoipa::path(get, path = "/api/v1/mail/jobs/{job_id}", summary = "Inspect a background job",
    params(("job_id" = String, Path)),
    responses((status = 200, description = "Job variant with progress and outcome", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_job_detail() {}
#[utoipa::path(get, path = "/api/v1/mail/sync/status", summary = "Sync status",
    params(("account_id" = String, Query)),
    responses((status = 200, description = "The `SyncStatus` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_sync_status() {}

#[utoipa::path(post, path = "/api/v1/mail/sync", summary = "Trigger default-account sync",
    responses((status = 200, description = "Sync triggered", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_sync() {}

#[utoipa::path(post, path = "/api/v1/mail/sync/all", summary = "Trigger global sync",
    responses((status = 200, description = "Per-account sync results", body = SyncAllResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_sync_all() {}

#[utoipa::path(post, path = "/api/v1/mail/sync/preview", summary = "Preview accounts selected for global sync",
    responses((status = 200, description = "Sync targets preview", body = SyncPreviewResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_sync_preview() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/archive", summary = "Archive messages",
    request_body = crate::request_types::MessageIdsRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_archive() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/trash", summary = "Trash messages",
    request_body = crate::request_types::MessageIdsRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_trash() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/spam", summary = "Mark messages as spam",
    request_body = crate::request_types::MessageIdsRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_spam() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/star", summary = "Star or unstar messages",
    request_body = crate::request_types::StarRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_star() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/read", summary = "Mark messages read or unread",
    request_body = crate::request_types::ReadRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_read() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/read-and-archive", summary = "Read and archive messages",
    request_body = crate::request_types::MessageIdsRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_read_archive() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/labels", summary = "Add or remove labels",
    request_body = crate::request_types::ModifyLabelsRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_labels() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/move", summary = "Move messages to a label or folder",
    request_body = crate::request_types::MoveRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_move() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/route", summary = "Route messages from a queue to a label",
    request_body = crate::request_types::RouteRequest,
    responses((status = 200, description = "Mutation acknowledgement", body = MutationAckResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_route() {}

#[utoipa::path(post, path = "/api/v1/mail/mutations/undo", summary = "Undo a recent mutation",
    request_body = crate::routes_v6::UndoMutationBody,
    responses((status = 200, description = "The `MutationResult` or `Ack` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mutation_undo() {}

#[utoipa::path(get, path = "/api/v1/mail/actions/snooze/presets", summary = "List snooze presets",
    params(("time_zone" = Option<String>, Query)),
    responses((status = 200, description = "Available snooze presets", body = SnoozePresetsResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn action_snooze_presets() {}

#[utoipa::path(post, path = "/api/v1/mail/actions/snooze", summary = "Snooze messages",
    request_body = crate::request_types::SnoozeRequest,
    responses((status = 200, description = "Message snoozed", body = SnoozeResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn action_snooze() {}

#[utoipa::path(post, path = "/api/v1/mail/actions/unsubscribe", summary = "Unsubscribe from list mail",
    request_body = crate::request_types::UnsubscribeRequest,
    responses((status = 200, description = "Unsubscribed, or the page to open for a remote caller", body = UnsubscribeResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn action_unsubscribe() {}

#[utoipa::path(post, path = "/api/v1/mail/actions/unsubscribe-purge", summary = "Unsubscribe and clear sender footprint",
    request_body = crate::request_types::UnsubscribePurgeRequest,
    responses((status = 200, description = "Unsubscribe purge result", body = UnsubscribePurgeResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn action_unsubscribe_purge() {}

#[utoipa::path(
    post, path = "/api/v1/mail/actions/unsubscribe-preview/commit",
    summary = "Commit previewed unsubscribe and optionally clear mail",
    request_body = crate::request_types::CommitUnsubscribePreviewRequest,
    responses((status = 200, description = "Unsubscribe result", body = UnsubscribePurgeResponse),
        (status = 401, description = "Missing or invalid bridge token"),
        (status = 422, description = "Invalid or unsupported preview commit"))
)]
#[allow(dead_code)]
fn action_commit_unsubscribe_preview() {}

#[utoipa::path(post, path = "/api/v1/mail/actions/invite/reply", summary = "Reply to a calendar invite",
    request_body = crate::request_types::InviteReplyRequest,
    responses((status = 200, description = "Calendar invite reply preview or result", body = InviteReplyResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn action_invite_reply() {}

#[utoipa::path(post, path = "/api/v1/mail/attachments/open", summary = "Open an attachment",
    request_body = crate::request_types::AttachmentRequest,
    responses((status = 200, description = "Materialized attachment file metadata", body = AttachmentFileResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn attachment_open() {}

#[utoipa::path(post, path = "/api/v1/mail/attachments/download", summary = "Download an attachment",
    request_body = crate::request_types::AttachmentRequest,
    responses((status = 200, description = "Materialized attachment file metadata", body = AttachmentFileResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn attachment_download() {}

#[utoipa::path(
    post, path = "/api/v1/mail/attachments/transfer/metadata",
    summary = "Get attachment transfer metadata",
    request_body = crate::request_types::AttachmentRequest,
    responses((status = 200, description = "Attachment identifiers, size, checksum, and maximum chunk size for the transfer", body = mxr_protocol::AttachmentTransferMetadata),
        (status = 401, description = "Missing or invalid bridge token"))
)]
#[allow(dead_code)]
fn attachment_transfer_metadata() {}

#[utoipa::path(
    post, path = "/api/v1/mail/attachments/transfer/chunk",
    summary = "Read a bounded attachment transfer chunk",
    request_body = crate::request_types::AttachmentChunkRequest,
    responses((status = 200, description = "Base64-encoded attachment bytes at the requested offset", body = mxr_protocol::AttachmentChunk),
        (status = 401, description = "Missing or invalid bridge token"))
)]
#[allow(dead_code)]
fn attachment_transfer_chunk() {}

#[utoipa::path(
    get, path = "/api/v1/mail/attachments/transfer/chunk",
    summary = "Read a cacheable bounded attachment transfer chunk",
    params(
        ("message_id" = String, Query),
        ("attachment_id" = String, Query),
        ("offset" = u64, Query),
        ("length" = u32, Query)
    ),
    responses(
        (status = 200, description = "Base64-encoded attachment bytes at the requested offset", body = mxr_protocol::AttachmentChunk),
        (status = 304, description = "Not modified (ETag match)"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn attachment_transfer_chunk_get() {}

#[utoipa::path(post, path = "/api/v1/mail/labels/create", summary = "Create a label",
    request_body = crate::CreateLabelBody,
    responses((status = 200, description = "Created label or acknowledgement", body = LabelMutationResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn label_create() {}

#[utoipa::path(post, path = "/api/v1/mail/labels/rename", summary = "Rename a label",
    request_body = crate::RenameLabelBody,
    responses((status = 200, description = "Renamed label or acknowledgement", body = LabelMutationResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn label_rename() {}

#[utoipa::path(post, path = "/api/v1/mail/labels/delete", summary = "Delete a label",
    request_body = crate::DeleteLabelBody,
    responses((status = 200, description = "Label deleted", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn label_delete() {}
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct CategoriesResponse {
    categories: Vec<mxr_core::PersonalCategory>,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct CategoryMessagesResponse {
    envelopes: Vec<mxr_core::Envelope>,
    total: u32,
    has_more: bool,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct CategoryMembershipStatesResponse {
    states: Vec<mxr_core::CategoryMembershipState>,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct CategoryNamePreviewResponse {
    normalized_name: String,
    available: bool,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct CategoryMembershipAppliedResponse {
    mutation_id: String,
    added: u32,
    removed: u32,
}

#[derive(Debug, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum CategoryDeleteResponse {
    Preview(mxr_protocol::CategoryDeletePreview),
    Deleted(CategoryDeletedResponse),
}

#[derive(Debug, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[allow(dead_code)]
struct CategoryDeletedResponse {
    category_id: mxr_core::CategoryId,
    name: String,
}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct CategoryMembershipUndoneResponse {
    restored: u32,
    skipped: u32,
}

#[utoipa::path(
    get,
    path = "/api/v1/mail/categories",
    summary = "List personal categories",
    params(("account_id" = Option<String>, Query, description = "Filter membership counts to this account")),
    responses(
        (status = 200, description = "Personal categories and account-scoped counts", body = CategoriesResponse),
        (status = 400, description = "Malformed account id"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_list() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/categories/messages",
    summary = "List messages in a personal category",
    params(
        ("category_id" = String, Query, description = "Stable category id"),
        ("account_id" = Option<String>, Query, description = "Restrict messages to this account"),
        ("limit" = Option<u32>, Query, description = "Page size; defaults to 50"),
        ("offset" = Option<u32>, Query, description = "Zero-based page offset")
    ),
    responses(
        (status = 200, description = "Page of category messages", body = CategoryMessagesResponse),
        (status = 400, description = "Missing or invalid category id"),
        (status = 404, description = "Category was not found"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_messages() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/compose/models",
    summary = "List models available to compose under the compose route and privacy policy",
    responses(
        (status = 200, description = "Compose model choices, locality and availability", body = crate::compose_assist_routes::ComposeModelsResponse),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_compose_models() {}
#[utoipa::path(
    post,
    path = "/api/v1/mail/categories/memberships",
    summary = "Read category assignments for selected messages",
    request_body = crate::CategoryMembershipStateBody,
    responses(
        (status = 200, description = "Membership counts for each selected category", body = CategoryMembershipStatesResponse),
        (status = 400, description = "Malformed account, message, or category id"),
        (status = 422, description = "The daemon rejected this account-scoped lookup"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_memberships() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/categories",
    summary = "Create a personal category",
    request_body = crate::CategoryNameBody,
    responses(
        (status = 200, description = "Updated personal category catalog", body = CategoriesResponse),
        (status = 422, description = "The daemon rejected an invalid or duplicate category name"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_create() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/categories/name/preview",
    summary = "Validate a personal category name without changing the catalog",
    request_body = crate::CategoryNamePreviewBody,
    responses(
        (status = 200, description = "Normalized name and whether it is available", body = CategoryNamePreviewResponse),
        (status = 400, description = "Malformed category id"),
        (status = 422, description = "The daemon rejected an invalid category name"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_name_preview() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/categories/rename",
    summary = "Rename a personal category while preserving its id and memberships",
    request_body = crate::RenameCategoryBody,
    responses(
        (status = 200, description = "Updated personal category catalog", body = CategoriesResponse),
        (status = 400, description = "Malformed category id"),
        (status = 422, description = "The daemon rejected an invalid or duplicate category name"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_rename() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/categories/assignment/preview",
    summary = "Preview category assignments for selected messages",
    request_body = crate::CategoryMembershipBody,
    responses(
        (status = 200, description = "Stale-safe assignment preview and confirmation token", body = mxr_protocol::CategoryMembershipPreview),
        (status = 400, description = "Malformed account, message, or category id"),
        (status = 422, description = "The daemon rejected this account-scoped selection or category"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_assignment_preview() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/categories/assignment/apply",
    summary = "Apply previewed category assignments",
    request_body = crate::CategoryTokenBody,
    responses(
        (status = 200, description = "Applied assignment counts and Undo mutation id", body = CategoryMembershipAppliedResponse),
        (status = 422, description = "The daemon rejected an invalid, stale, or expired preview token"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_assignment_apply() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/categories/delete",
    summary = "Preview category deletion or apply its stale-safe preview",
    request_body = crate::DeleteCategoryBody,
    responses(
        (status = 200, description = "Deletion preview, or deleted category id and name", body = CategoryDeleteResponse),
        (status = 400, description = "Malformed category id"),
        (status = 404, description = "Category was not found"),
        (status = 422, description = "The daemon rejected a stale, missing, or expired preview token"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_delete() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/categories/undo",
    summary = "Undo a category assignment mutation",
    request_body = crate::CategoryUndoBody,
    responses(
        (status = 200, description = "Restored and skipped membership counts", body = CategoryMembershipUndoneResponse),
        (status = 404, description = "Mutation was not found"),
        (status = 422, description = "The daemon rejected an invalid, stale, or expired mutation id"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn categories_undo() {}
#[utoipa::path(post, path = "/api/v1/mail/snoozed/{message_id}/wake", summary = "Wake one snoozed message",
    params(("message_id" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_unsnooze_one() {}

#[utoipa::path(get, path = "/api/v1/mail/reply-later", summary = "List reply-later messages",
    responses((status = 200, description = "The `ReplyQueue` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn reply_later_list() {}

#[utoipa::path(post, path = "/api/v1/mail/reply-later/{message_id}", summary = "Set or clear reply-later",
    params(("message_id" = String, Path)),
    request_body = crate::routes_v6::SetReplyLaterBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn reply_later_set() {}

#[utoipa::path(post, path = "/api/v1/mail/reminders", summary = "Schedule an auto-reminder",
    request_body = crate::routes_v6::SetAutoReminderBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn reminders_set() {}

#[utoipa::path(delete, path = "/api/v1/mail/reminders/{message_id}", summary = "Cancel an auto-reminder",
    params(("message_id" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn reminders_cancel() {}

#[utoipa::path(get, path = "/api/v1/mail/scheduled-sends", summary = "List pending scheduled sends",
    params(("account" = Option<String>, Query)),
    responses((status = 200, description = "Pending scheduled sends", body = ScheduledSendsResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn scheduled_sends_list() {}
#[utoipa::path(post, path = "/api/v1/mail/scheduled-sends", request_body = crate::request_types::ScheduleStoredDraftRequest, responses((status = 200, description = "Scheduled draft", body = ResponseData), (status = 422, description = "Managed attachments require explicit review")))]
#[allow(dead_code)]
fn scheduled_sends_create() {}
#[utoipa::path(
    delete,
    path = "/api/v1/mail/scheduled-sends/{draft_id}",
    summary = "Cancel a scheduled send",
    params(
        ("draft_id" = String, Path, description = "The scheduled draft"),
        ("undo_window" = Option<bool>, Query, description = "The send was held for a client's undo window; kept out of the activity log")
    ),
    responses(
        (status = 200, description = "Ack", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token"),
        (status = 400, description = "The draft id is not valid"),
        (status = 404, description = "No send is waiting for this draft"),
        (status = 422, description = "The send has already started")
    )
)]
#[allow(dead_code)]
fn scheduled_sends_cancel() {}

#[utoipa::path(get, path = "/api/v1/mail/snippets", summary = "List snippets",
    responses((status = 200, description = "The `Snippets` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn snippets_list() {}

#[utoipa::path(post, path = "/api/v1/mail/snippets", summary = "Create or update a snippet",
    request_body = crate::routes_v6::SetSnippetBody,
    responses((status = 200, description = "The `SnippetData` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn snippets_set() {}

#[utoipa::path(delete, path = "/api/v1/mail/snippets/{name}", summary = "Delete a snippet",
    params(("name" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn snippets_delete() {}

#[utoipa::path(get, path = "/api/v1/mail/sender", summary = "Sender profile",
    params(
        ("account_id" = String, Query),
        ("email" = String, Query)
    ),
    responses((status = 200, description = "The `SenderProfile` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn sender_profile() {}

#[utoipa::path(get, path = "/api/v1/mail/contacts/autocomplete", summary = "Prefix-search known senders",
    params(
        ("q" = Option<String>, Query),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "Known senders matching the query", body = crate::routes_v6::ContactsAutocompleteResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn contacts_autocomplete() {}

#[utoipa::path(get, path = "/api/v1/mail/screener/queue", summary = "List screener queue",
    params(
        ("account_id" = String, Query),
        ("limit" = Option<u32>, Query),
        ("all_senders" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `ScreenerQueue` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn screener_queue() {}

#[utoipa::path(get, path = "/api/v1/mail/screener/decisions", summary = "List screener decisions",
    params(("account_id" = String, Query)),
    responses((status = 200, description = "The `ScreenerDecisions` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn screener_decisions_list() {}

#[utoipa::path(post, path = "/api/v1/mail/screener/decisions", summary = "Set screener decision",
    request_body = crate::routes_v6::SetScreenerDecisionBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn screener_decisions_set() {}

#[utoipa::path(delete, path = "/api/v1/mail/screener/decisions", summary = "Clear screener decision",
    request_body = crate::routes_v6::ClearScreenerDecisionBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn screener_decisions_clear() {}

#[utoipa::path(post, path = "/api/v1/mail/threads/{thread_id}/summarize", summary = "Summarize a thread",
    params(("thread_id" = String, Path)),
    responses((status = 200, description = "The `ThreadSummary` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn thread_summarize() {}

#[utoipa::path(post, path = "/api/v1/mail/drafts/compose", summary = "Generate an LLM draft (new message or reply)",
    request_body = crate::routes_v6::DraftComposeBody,
    responses((status = 200, description = "The `DraftComposed` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_draft_compose() {}

#[utoipa::path(post, path = "/api/v1/mail/drafts/refine", summary = "Refine draft text with LLM",
    request_body = crate::routes_v6::DraftRefineBody,
    responses((status = 200, description = "The `DraftRefined` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_draft_refine() {}
#[utoipa::path(
    post,
    path = "/api/v1/mail/compose/assist",
    summary = "Writing help for the text in a compose box: write it, finish it, polish it or edit a selection. Returns a proposal and changes nothing",
    request_body = crate::compose_assist_routes::ComposeAssistBody,
    responses(
        (status = 200, description = "A proposal: the whole proposed text, the word diff from yours, the gaps left, and which of your sentences changed", body = crate::compose_assist_routes::ComposeAssistResponse),
        (status = 401, description = "Missing or invalid bridge token"),
        (status = 422, description = "Nothing to finish, a selection off a character boundary, text too long, or a privacy setting that stops the model")
    )
)]
#[allow(dead_code)]
fn mail_compose_assist() {}
#[utoipa::path(
    post,
    path = "/api/v1/mail/compose/apply",
    summary = "Write an accepted proposal into a stored draft's text region; refused if that text changed since the proposal",
    request_body = crate::compose_assist_routes::ComposeApplyBody,
    responses(
        (status = 200, description = "The draft now holds the proposal", body = crate::compose_assist_routes::ComposeApplyResponse),
        (status = 401, description = "Missing or invalid bridge token"),
        (status = 422, description = "The proposal expired, belongs to another draft, or the draft's text changed")
    )
)]
#[allow(dead_code)]
fn mail_compose_apply() {}
#[utoipa::path(post, path = "/api/v1/mail/humanizer/score", summary = "Score draft for human-like voice",
    request_body = crate::routes_v6::HumanizerTextBody,
    responses((status = 200, description = "The `HumanizerScore` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_humanizer_score() {}

#[utoipa::path(post, path = "/api/v1/mail/humanizer/rewrite", summary = "Rewrite draft toward target voice",
    request_body = crate::routes_v6::HumanizerTextBody,
    responses((status = 200, description = "The `HumanizerRewrite` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_humanizer_rewrite() {}

#[utoipa::path(get, path = "/api/v1/mail/relationship", summary = "Relationship profile for a contact",
    params(
        ("account_id" = String, Query),
        ("email" = String, Query)
    ),
    responses((status = 200, description = "The `RelationshipProfile` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_relationship_profile() {}

#[utoipa::path(post, path = "/api/v1/mail/relationship/rebuild", summary = "Rebuild relationship analytics",
    request_body = crate::routes_v6::RebuildRelationshipBody,
    responses((status = 200, description = "The `RelationshipProfile` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_relationship_rebuild() {}
#[utoipa::path(
    post, path = "/api/v1/mail/relationships/rebuild",
    summary = "Rebuild relationship profiles for every contact with recent mail, or count them on a dry run",
    request_body = crate::request_types::RebuildRelationshipsRequest,
    responses((status = 200, description = "Contacts and model calls, made or predicted", body = crate::request_types::RebuildRelationshipsResponse),
        (status = 401, description = "Missing or invalid bridge token"))
)]
#[allow(dead_code)]
fn mail_relationships_rebuild() {}
#[utoipa::path(get, path = "/api/v1/mail/commitments", summary = "List detected commitments",
    params(
        ("account_id" = String, Query),
        ("email" = Option<String>, Query),
        ("status" = Option<mxr_protocol::CommitmentStatusData>, Query)
    ),
    responses((status = 200, description = "The `Commitments` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_commitments_list() {}

#[utoipa::path(post, path = "/api/v1/mail/commitments/{commitment_id}/resolve", summary = "Resolve a commitment",
    params(("commitment_id" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_commitments_resolve() {}

#[utoipa::path(post, path = "/api/v1/mail/commitments/{commitment_id}/reopen", summary = "Reopen a resolved commitment",
    params(("commitment_id" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_commitments_reopen() {}

#[utoipa::path(get, path = "/api/v1/mail/threads/{thread_id}/briefing", summary = "Briefing for a dormant thread",
    params(
        ("thread_id" = String, Path),
        ("refresh" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `ThreadBriefing` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_thread_briefing() {}

#[utoipa::path(get, path = "/api/v1/mail/contacts/briefing", summary = "Recipient briefing for compose context",
    params(
        ("account_id" = String, Query),
        ("email" = String, Query),
        ("refresh" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `RecipientBriefing` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_contacts_briefing() {}

#[utoipa::path(get, path = "/api/v1/mail/contacts/expert", summary = "Find experts who answered similar questions",
    params(
        ("account_id" = String, Query),
        ("query" = String, Query),
        ("include_self" = Option<bool>, Query),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `Experts` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_contacts_expert() {}

#[utoipa::path(get, path = "/api/v1/mail/owed", summary = "List threads that owe a reply",
    params(
        ("account" = Option<String>, Query),
        ("older_than_days" = Option<u32>, Query),
        ("within_days" = Option<u32>, Query),
        ("limit" = Option<u32>, Query),
        ("all" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `OwedReplies` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_owed() {}

#[utoipa::path(get, path = "/api/v1/mail/desk", summary = "The desk: owed replies, due promises, waiting threads and new mail from people",
    params(
        ("account" = Option<String>, Query),
        ("lane_limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `Desk` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_desk() {}

#[utoipa::path(post, path = "/api/v1/mail/desk/dismiss", summary = "Done waiting: take threads off the desk's Waiting lane (dry_run previews)",
    request_body = crate::insight_routes::DeskThreadsBody,
    responses((status = 200, description = "The `DeskThreadsDismissed` variant", body = ResponseData),
              (status = 400, description = "Empty thread_ids"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_desk_dismiss() {}

#[utoipa::path(post, path = "/api/v1/mail/desk/restore", summary = "Undo done waiting",
    request_body = crate::insight_routes::DeskThreadsBody,
    responses((status = 200, description = "The `DeskThreadsRestored` variant", body = ResponseData),
              (status = 400, description = "Empty thread_ids"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_desk_restore() {}

/// Body of `POST /api/v1/mail/desk/done`.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct DeskDoneBody {
    items: Vec<mxr_protocol::DeskDoneItemData>,
    /// Preview only; nothing changes.
    dry_run: Option<bool>,
}

#[utoipa::path(
    post,
    path = "/api/v1/mail/desk/done",
    summary = "Done: put desk items away (archive, mark read, keep off the desk; resolve a promise). dry_run previews",
    request_body = DeskDoneBody,
    responses(
        (
            status = 200,
            description = "The `DeskItemsResolved` variant: one outcome per item and the undo id",
            body = ResponseData
        ),
        (status = 400, description = "No items"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_desk_done() {}

/// Body of `POST /api/v1/mail/desk/later`.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct DeskLaterBody {
    thread_ids: Vec<String>,
    /// The instant the client previewed, as RFC3339. Never a phrase: resolve
    /// it with `/api/v1/mail/time/resolve` and send the chosen `at`.
    until: String,
    /// Preview only; nothing changes.
    dry_run: Option<bool>,
}

#[utoipa::path(
    post,
    path = "/api/v1/mail/desk/later",
    summary = "Reply later, or bring back if nobody replies, until a time (by who wrote last). dry_run previews",
    request_body = DeskLaterBody,
    responses(
        (
            status = 200,
            description = "The `ThreadsDeferred` variant: one item per conversation and the undo id",
            body = ResponseData
        ),
        (status = 400, description = "No conversations"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_desk_later() {}
#[utoipa::path(get, path = "/api/v1/mail/whois", summary = "Explain a person or term from local evidence",
    params(
        ("query" = String, Query),
        ("account" = Option<String>, Query),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `EntityExplanation` variant", body = ResponseData),
              (status = 400, description = "Blank query"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_whois() {}

#[utoipa::path(get, path = "/api/v1/mail/send-time", summary = "Recommend a send time for recipients",
    params(
        ("recipients" = String, Query, description = "Comma-separated recipient email addresses"),
        ("account" = Option<String>, Query),
        ("proposed_at" = Option<chrono::DateTime<chrono::Utc>>, Query)
    ),
    responses((status = 200, description = "The `SendTimeRecommendationResponse` variant", body = ResponseData),
              (status = 400, description = "Empty recipients"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_send_time() {}

#[utoipa::path(post, path = "/api/v1/mail/archive-ask", summary = "Ask the archive a question with citations",
    request_body = crate::insight_routes::ArchiveAskBody,
    responses((status = 200, description = "The `ArchiveAnswer` variant", body = ResponseData),
              (status = 400, description = "Blank question"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_archive_ask() {}
/// Typed so generated clients get the query and the answer: the web app's
/// time fields call this on every debounced keystroke.
#[utoipa::path(
    get,
    path = "/api/v1/mail/time/resolve",
    summary = "Resolve a natural-language time phrase",
    params(
        ("input" = String, Query, description = "The phrase, such as \"fri 3\" or \"in 2d\""),
        (
            "now" = Option<chrono::DateTime<chrono::Utc>>,
            Query,
            description = "RFC3339 anchor for relative phrases; defaults to the daemon's clock"
        ),
        (
            "time_zone" = Option<String>,
            Query,
            description = "IANA zone to resolve in, such as \"Europe/London\"; defaults to the daemon's zone"
        ),
    ),
    responses(
        (
            status = 200,
            description = "The `ResolvedTime` variant: exactly one of `resolution` and `error` is set",
            body = ResponseData
        ),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_time_resolve() {}
#[utoipa::path(
    post,
    path = "/api/v1/mail/compose/session/promises",
    summary = "Find promises in an outgoing compose session",
    request_body = crate::promise_routes::DetectComposePromisesRequest,
    responses(
        (
            status = 200,
            description = "The `Promises` variant. A missing, blocked or slow model is a status, never an error",
            body = ResponseData
        ),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn compose_session_promises() {}
#[utoipa::path(
    post,
    path = "/api/v1/mail/commitments",
    summary = "Keep a promise from a sent message as a dated commitment",
    request_body = crate::promise_routes::RecordPromiseRequest,
    responses(
        (
            status = 200,
            description = "The `RecordedPromise` variant; with `dry_run` nothing is stored and the id is empty",
            body = ResponseData
        ),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_commitments_record() {}
#[utoipa::path(get, path = "/api/v1/mail/threads/{thread_id}/context", summary = "Store facts for the reader's context block",
    params(("thread_id" = String, Path)),
    responses((status = 200, description = "The `ThreadContext` variant", body = ResponseData),
              (status = 400, description = "Malformed thread_id"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_thread_context() {}

#[utoipa::path(get, path = "/api/v1/mail/threads/{thread_id}/context/gist", summary = "Model-written gist and ask for a conversation, cached per newest message",
    params(
        ("thread_id" = String, Path),
        ("refresh" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `ThreadGist` variant", body = ResponseData),
              (status = 400, description = "Malformed thread_id"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_thread_gist() {}

#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct ThreadGistsBody {
    thread_ids: Vec<String>,
    generate: Option<bool>,
    automated: Option<bool>,
}

#[utoipa::path(
    post,
    path = "/api/v1/mail/gists",
    summary = "List-row gists for many conversations: cached ones at once, missing ones queued with generate",
    request_body = ThreadGistsBody,
    responses(
        (
            status = 200,
            description = "The `ThreadGists` variant: model state, cached gists, queued and skipped ids",
            body = ResponseData
        ),
        (status = 400, description = "A malformed thread id or more than 100 ids"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_thread_gists() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/threads/previews",
    summary = "Headline facts for up to 100 threads with no bodies: subject, latest sender, date, snippet, counts, attachments",
    request_body = crate::thread_context_routes::ThreadPreviewsBody,
    responses(
        (
            status = 200,
            description = "The `ThreadPreviews` variant, in request order; unknown ids are left out",
            body = ResponseData
        ),
        (status = 400, description = "No threads, a malformed thread id, or more than 100"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_thread_previews() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/todos",
    summary = "The Todos runway: Now, Coming up by week, Later, Whenever and Done this week",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("mark_seen" = Option<bool>, Query, description = "Record that Todos was opened, so the expired count starts again"),
    ),
    responses(
        (status = 200, description = "The `TodoRunway` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todos_runway() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/todos",
    summary = "Make a to-do from a message yourself (dry_run previews)",
    request_body = crate::todo_routes::TodoCreateBody,
    responses(
        (status = 200, description = "The `TodoChange` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todos_create() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/todos/in/{state}",
    summary = "Every to-do in one state, newest change first; `expired` is the Expired list",
    params(
        ("state" = String, Path, description = "`open`, `done`, `dismissed` or `expired`"),
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("limit" = Option<u32>, Query, description = "Rows (default 200)"),
    ),
    responses(
        (status = 200, description = "The `Todos` variant", body = ResponseData),
        (status = 400, description = "Unknown state"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todos_in_state() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/todos/{todo_id}",
    summary = "One to-do with where each of its fields came from",
    params(("todo_id" = String, Path, description = "A full id or a unique prefix")),
    responses(
        (status = 200, description = "The `Todo` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todo_get() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/todos/{todo_id}/payment-details",
    summary = "Extract payment details and references from a to-do's email and attachments with provenance",
    params(("todo_id" = String, Path, description = "A full id or a unique prefix")),
    responses(
        (status = 200, description = "The `TodoPaymentDetails` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todo_payment_details() {}

#[utoipa::path(get, path = "/api/v1/mail/todos/microsoft", summary = "Whether the optional ms-todo CLI is installed on the daemon", responses((status = 200, description = "The `MicrosoftTodoStatus` variant", body = ResponseData)))]
#[allow(dead_code)]
fn mail_microsoft_todo_status() {}

#[utoipa::path(post, path = "/api/v1/mail/todos/{todo_id}/microsoft", summary = "Preview or create a two-way Microsoft To Do task link", params(("todo_id" = String, Path)), request_body = crate::todo_routes::MicrosoftTodoLinkBody, responses((status = 200, description = "The `MicrosoftTodoSend` variant", body = ResponseData), (status = 400, description = "Preview is stale or ms-todo is unavailable")))]
#[allow(dead_code)]
fn mail_microsoft_todo_link() {}

#[utoipa::path(post, path = "/api/v1/mail/todos/microsoft/sync", summary = "Reconcile linked tasks without discarding conflicting edits", request_body = crate::todo_routes::MicrosoftTodoSyncBody, responses((status = 200, description = "The `MicrosoftTodoSync` variant", body = ResponseData)))]
#[allow(dead_code)]
fn mail_microsoft_todo_sync() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/todos/state",
    summary = "Tick off, reopen or mark to-dos not a to-do (dry_run previews)",
    request_body = crate::todo_routes::TodoStateBody,
    responses(
        (status = 200, description = "The `TodoChange` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todos_state() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/todos/{todo_id}/resolution",
    summary = "Review, accept, dismiss or undo a later-email resolution offer",
    params(("todo_id" = String, Path, description = "A full id or a unique prefix")),
    request_body = crate::todo_routes::TodoResolutionBody,
    responses(
        (status = 200, description = "The `TodoChange` variant", body = ResponseData),
        (status = 400, description = "The offer is stale or the requested action is unavailable"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todo_resolve() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/todos/{todo_id}/schedule",
    summary = "Show a to-do on your own date, or clear it (dry_run previews)",
    params(("todo_id" = String, Path, description = "A full id or a unique prefix")),
    request_body = crate::todo_routes::TodoScheduleBody,
    responses(
        (status = 200, description = "The `TodoChange` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todo_schedule() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/todos/{todo_id}/edit",
    summary = "Correct a to-do's fields; it is yours from then on (dry_run previews)",
    params(("todo_id" = String, Path, description = "A full id or a unique prefix")),
    request_body = crate::todo_routes::TodoEditBody,
    responses(
        (status = 200, description = "The `TodoChange` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todo_edit() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/todos/catchup",
    summary = "The first run's one-time catch-up, with what was already over",
    params(("account" = Option<String>, Query, description = "Account id; omitted covers every account")),
    responses(
        (status = 200, description = "The `TodoCatchup` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todos_catchup_get() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/modes/guide",
    summary = "How a mode explains itself: header, empty states, why template, keys and hints",
    params(("mode" = Option<String>, Query, description = "`todo`; omitted returns every shipped mode")),
    responses(
        (status = 200, description = "The `ModeGuides` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_mode_guide() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/hints/{hint}",
    summary = "Dismiss a hint in every client, or show it again",
    params(("hint" = String, Path, description = "`todo.runway`")),
    request_body = crate::mode_routes::HintSeenBody,
    responses(
        (status = 200, description = "The `ModeGuides` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_hint_seen() {}

#[utoipa::path(
    post, path = "/api/v1/mail/rows/seen",
    summary = "Mark the opened Todos or Notices row revision seen, without completing it",
    request_body = crate::mode_routes::RowSeenBody,
    responses((status = 200, description = "Ack", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token"))
)]
#[allow(dead_code)]
fn mail_row_seen() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/arrivals",
    summary = "Now's arrivals line: every email first seen since Now was last opened, counted once by where it went, with Not-sure questions and the track record",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("mark_seen" = Option<bool>, Query, description = "True when Now opens: starts a visit"),
        ("since" = Option<String>, Query, description = "The window start the open visit was answered; a refetch that doesn't mark keeps it")
    ),
    responses(
        (status = 200, description = "The `Arrivals` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_arrivals() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/arrivals/list",
    summary = "The emails behind one count of the arrivals line, newest first, exactly as many as the count",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("bucket" = Option<String>, Query, description = "messages, todo, updates, reading, archive, screened_out, spam or sorting; omitted lists every arrival"),
        ("since" = Option<String>, Query, description = "RFC 3339; defaults to the line's window"),
        ("until" = Option<String>, Query, description = "RFC 3339; defaults to now"),
        ("limit" = Option<u32>, Query, description = "Default 100")
    ),
    responses(
        (status = 200, description = "The `ArrivalList` variant", body = ResponseData),
        (status = 400, description = "Unknown bucket, or until not after since"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_arrivals_list() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/arrivals/modes",
    summary = "Where each of up to 200 emails went and where it is now, for Inbox's mode chips",
    request_body = crate::arrival_routes::ArrivalModesBody,
    responses(
        (status = 200, description = "The `ArrivalModes` variant", body = ResponseData),
        (status = 400, description = "No ids, more than 200, or a bad id"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_arrivals_modes() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/messages/{message_id}/move",
    summary = "Move one email to a mode (X), or with sender set the sender's mode (P); Todos and Records add it there (dry_run previews)",
    params(("message_id" = String, Path, description = "The email")),
    request_body = crate::arrival_routes::MoveBody,
    responses(
        (status = 200, description = "The `MessageMoved` variant, with the correction id undo takes", body = ResponseData),
        (status = 400, description = "Unknown mode or bad id"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_message_move() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/moves/{correction_id}/undo",
    summary = "Put a move back exactly as it was; undoing twice changes nothing",
    params(("correction_id" = i64, Path, description = "From the move's outcome")),
    responses(
        (status = 200, description = "The `MoveUndone` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_move_undo() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/corrections",
    summary = "Every move, sender mode and Not-sure answer, newest first",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("limit" = Option<u32>, Query, description = "Default 50")
    ),
    responses(
        (status = 200, description = "The `Corrections` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_corrections() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/codes",
    summary = "One-time codes from the last day's mail, newest first, each current or expired",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("limit" = Option<u32>, Query, description = "Most codes returned; default 10, at most 50")
    ),
    responses(
        (status = 200, description = "The `OneTimeCodes` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_codes() {}

#[utoipa::path(
    get, path = "/api/v1/mail/classify/report",
    summary = "Stored fallback clusters and pending assessment counts; local and read-only",
    params(("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("limit" = Option<u32>, Query, description = "Emails examined; default 1000, maximum 10000")),
    responses((status = 200, description = "The ClassifyReport variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token"))
)]
#[allow(dead_code)]
fn mail_classify_report() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/now",
    summary = "Now: People, Due soon, one Notices card and an evening newsletter pick, at most three items each",
    params(("account" = Option<String>, Query, description = "Account id; omitted covers every account")),
    responses(
        (status = 200, description = "The `Now` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_now() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/now/breakthroughs/dismiss",
    summary = "Dismiss active importance breakthroughs without archiving their emails",
    request_body = crate::mode_routes::DismissImportanceBody,
    responses(
        (status = 200, description = "Ack", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_now_breakthroughs_dismiss() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/rail",
    summary = "The rail: Now, the five modes and Inbox with keys, counts and early-version notes, plus More",
    params(("account" = Option<String>, Query, description = "Account id; omitted covers every account")),
    responses(
        (status = 200, description = "The `Rail` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_rail() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/freshness",
    summary = "Freshness: the newest mail received, each account's sync health and the last arrivals with their modes",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account: the freshest mail and the worst sync state"),
        ("limit" = Option<u32>, Query, description = "Arrivals to return; default 5, at most 50"),
    ),
    responses(
        (status = 200, description = "The `Freshness` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_freshness() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/modes/membership",
    summary = "Which modes hold one thread and why, named by the thread or one of its messages",
    params(
        ("thread_id" = Option<String>, Query, description = "The thread"),
        ("message_id" = Option<String>, Query, description = "Or one of its messages"),
        ("limit" = Option<u32>, Query, description = "Keep per-message evidence only for the newest `limit` messages"),
    ),
    responses(
        (status = 200, description = "The `ModeMembership` variant", body = ResponseData),
        (status = 400, description = "Neither id given"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_mode_membership_get() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/modes/membership",
    summary = "Which modes hold each of up to 100 threads, in request order",
    request_body = crate::mode_routes::ModeMembershipBody,
    responses(
        (status = 200, description = "The `ModeMembership` variant", body = ResponseData),
        (status = 400, description = "No threads, or more than 100"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_mode_membership_post() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/modes/{mode}/done",
    summary = "Done here: threads, a sender's threads or named to-dos leave one mode, archived only when no other mode holds them (dry_run previews)",
    params(("mode" = String, Path, description = "`messages`, `todo`, `updates` or `reading`")),
    request_body = crate::mode_routes::ModeDoneBody,
    responses(
        (status = 200, description = "The `ModeDone` variant: one outcome per thread with its handoff copy, and the undo id", body = ResponseData),
        (status = 400, description = "Unknown mode or no threads"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_mode_done() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/people",
    summary = "Messages: conversations needing attention by default; explicit All conversations includes history",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("turn" = Option<String>, Query, description = "Omit for Needs attention; `all` includes conversation history; `mine` or `theirs` selects a side's turn"),
        ("unread" = Option<bool>, Query, description = "`true`: only rows with unread mail from them. Counts in the response are unchanged"),
        ("pace" = Option<bool>, Query, description = "`true`: only rows where your turn has run past your usual pace. Counts in the response are unchanged"),
        ("limit" = Option<u32>, Query, description = "Rows in Recent and Quiet (default 50); totals count all"),
    ),
    responses(
        (status = 200, description = "The `Messages` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_people() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/people/page",
    summary = "A person's page: relationship line, every topic, and the selected topic as new text with trimmed markers",
    params(
        ("person" = String, Query, description = "A row id (`person:<email>`, `group:<thread>`) or an address"),
        ("topic" = Option<String>, Query, description = "Thread id of the conversation to show"),
        ("conversation" = Option<bool>, Query, description = "`false` returns the profile only, with no conversation or message text; default true"),
        ("account" = Option<String>, Query, description = "Account id; omitted searches every account"),
    ),
    responses(
        (status = 200, description = "The `PersonPage` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_people_page() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/people/ack",
    summary = "Got it: a short acknowledgement in your usual greeting and sign-off (dry_run previews the exact text)",
    request_body = crate::messages_routes::AckBody,
    responses(
        (status = 200, description = "The `MessagesAck` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_people_ack() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/people/merge",
    summary = "Merge addresses into one person, by hand (dry_run previews)",
    request_body = crate::messages_routes::MergeBody,
    responses(
        (status = 200, description = "The `PersonMerge` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_people_merge() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/people/split",
    summary = "Take an address back out of its person (dry_run previews)",
    request_body = crate::messages_routes::SplitBody,
    responses(
        (status = 200, description = "The `PersonMerge` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_people_split() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/people/merge-suggestions",
    summary = "Merges mxr suggests: the same name on addresses you have written to. Never applied on its own",
    params(("account" = Option<String>, Query, description = "Account id; omitted covers every account")),
    responses(
        (status = 200, description = "The `MergeSuggestions` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_people_merge_suggestions() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/records",
    summary = "Records' ledger: records by month with counts, totals, facets and what is coming up",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("kind" = Option<String>, Query, description = "Comma-separated kinds: receipt, order, booking, invoice, statement, ticket, contract, warranty, account"),
        ("issuer" = Option<String>, Query, description = "One issuer: the issuer page"),
        ("year" = Option<i32>, Query, description = "By the transaction's date"),
        ("min_amount_minor" = Option<i64>, Query, description = "At least this, in minor units"),
        ("max_amount_minor" = Option<i64>, Query, description = "At most this, in minor units"),
        ("has_pdf" = Option<bool>, Query, description = "With or without a PDF"),
        ("checked" = Option<bool>, Query, description = "Every amount and date confirmed, or not"),
        ("group" = Option<String>, Query, description = "One trip or series"),
        ("limit" = Option<u32>, Query, description = "Rows on this page (default 200)"),
        ("offset" = Option<u32>, Query, description = "Rows to skip"),
    ),
    responses(
        (status = 200, description = "The `RecordLedger` variant", body = ResponseData),
        (status = 400, description = "Unknown kind"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_records_ledger() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/records/answer",
    summary = "The answer box: the field a query asks for from record fields, with no model; falls back to mxr ask only when no record matches",
    params(
        ("q" = String, Query, description = "What you remember: \"lisbon booking ref\""),
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("fallback" = Option<bool>, Query, description = "Fall back to mxr ask over all mail (default true)"),
        ("limit" = Option<u32>, Query, description = "Records in \"also matching\" (default 4)"),
        ("list" = Option<bool>, Query, description = "Every match as a list, whatever the query asks for (default false)"),
        ("offset" = Option<u32>, Query, description = "Where a list's page starts (default 0)"),
        ("list_limit" = Option<u32>, Query, description = "Records in a list's page (default 200)"),
    ),
    responses(
        (status = 200, description = "The `RecordAnswer` variant", body = ResponseData),
        (status = 400, description = "Empty query"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_records_answer() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/records/subscriptions",
    summary = "Subscriptions: receipts and invoices at a steady cadence, with next charge, yearly cost, price changes, status and totals per currency",
    params(("account" = Option<String>, Query, description = "Account id; omitted covers every account")),
    responses(
        (status = 200, description = "The `RecordSubscriptions` variant", body = ResponseData),
        (status = 400, description = "Bad account id"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_records_subscriptions() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/records/{record_id}",
    summary = "One record's card: every field with where it came from, its documents and source emails",
    params(("record_id" = String, Path, description = "A full id or a unique prefix")),
    responses(
        (status = 200, description = "The `Record` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_record_get() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/records/{record_id}/field",
    summary = "Fix, confirm or clear a record field, or mark the card checked (dry_run previews)",
    params(("record_id" = String, Path, description = "A full id or a unique prefix")),
    request_body = crate::record_routes::RecordFieldBody,
    responses(
        (status = 200, description = "The `RecordChange` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_record_field() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/records/dismiss",
    summary = "Not a record, or back again; the email is never touched (dry_run previews)",
    request_body = crate::record_routes::RecordDismissBody,
    responses(
        (status = 200, description = "The `RecordChange` variant", body = ResponseData),
        (status = 400, description = "No record ids"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_records_dismiss() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/records/file",
    summary = "File an email as a record yourself (dry_run returns the card it would file)",
    request_body = crate::record_routes::RecordFileBody,
    responses(
        (status = 200, description = "The `RecordChange` variant", body = ResponseData),
        (status = 400, description = "Invalid message id"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_records_file() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/records/sender",
    summary = "Always or never file a sender's mail (dry_run previews)",
    request_body = crate::record_routes::RecordSenderBody,
    responses(
        (status = 200, description = "The `RecordChange` variant", body = ResponseData),
        (status = 400, description = "Invalid message id or verdict"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_records_sender() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/records/export",
    summary = "Export records as CSV, and PDFs to a folder; dry_run returns the row count, totals, unchecked rows and missing PDFs for the same rows",
    request_body = crate::record_routes::RecordExportBody,
    responses(
        (status = 200, description = "The `RecordExport` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_records_export() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/reading",
    summary = "Newsletters' edition: bands since your last visit, earlier and fading, ranked by what you read, with Later and the sources",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("mark_visit" = Option<bool>, Query, description = "Record that Newsletters was opened"),
    ),
    responses(
        (status = 200, description = "The `ReadingEdition` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_edition() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/reading/items/{item_key}",
    summary = "One newsletter item for the reader: text, saved article, highlights and minutes left. Never fetches",
    params(("item_key" = String, Path, description = "`<message id>:<index>`, URL-encoded")),
    responses(
        (status = 200, description = "The `ReadingItem` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_item() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/later",
    summary = "Put newsletter items on Later or take them off (dry_run previews)",
    request_body = crate::reading_routes::ReadingLaterBody,
    responses(
        (status = 200, description = "The `ReadingLater` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_later() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/engagement",
    summary = "Local reading engagement (opened, time, progress); not written with MXR_ACTIVITY=off",
    request_body = crate::reading_routes::ReadingEngagementBody,
    responses(
        (status = 200, description = "The `ReadingEngagement` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_engagement() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/items/{item_key}/article",
    summary = "Fetch and save the article a newsletter item links to, contacting its site; private addresses are refused",
    params(("item_key" = String, Path, description = "`<message id>:<index>`, URL-encoded")),
    request_body = crate::reading_routes::ReadingArticleBody,
    responses(
        (status = 200, description = "The `ReadingArticle` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_article() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/reading/highlights",
    summary = "Every newsletter highlight, with the same as one Markdown document",
    params(("account" = Option<String>, Query, description = "Account id; omitted covers every account")),
    responses(
        (status = 200, description = "The `ReadingHighlights` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_highlights_get() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/highlights",
    summary = "Save a passage from a newsletter item, with an optional note",
    request_body = crate::reading_routes::ReadingHighlightBody,
    responses(
        (status = 200, description = "The `ReadingHighlight` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_highlights_post() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/highlights/{id}/note",
    summary = "Change a highlight's note; a blank note clears it. Highlights made in Marginalia are refused. The run returns a mutation id for undo",
    params(("id" = String, Path, description = "The highlight's id")),
    request_body = crate::reading_routes::ReadingHighlightNoteBody,
    responses(
        (status = 200, description = "The `ReadingHighlightChanged` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_highlight_note() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/highlights/{id}/remove",
    summary = "Remove a highlight, or with `dry_run` name what it would remove. Highlights made in Marginalia are refused. The run returns a mutation id for undo",
    params(("id" = String, Path, description = "The highlight's id")),
    request_body(content = crate::reading_routes::ReadingHighlightRemoveBody, description = "Optional; omitted removes"),
    responses(
        (status = 200, description = "The `ReadingHighlightChanged` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_highlight_remove() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/sources",
    summary = "Per-source Newsletters settings: the sender's own layout, or no more unsubscribe offers",
    request_body = crate::reading_routes::ReadingSourceBody,
    responses(
        (status = 200, description = "The `ReadingSource` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_sources() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/reading/marginalia",
    summary = "Whether Marginalia is connected, where, and how many items were sent",
    responses(
        (status = 200, description = "The `MarginaliaStatus` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_marginalia_get() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/marginalia",
    summary = "Connect Marginalia with its site and a personal token (checked first), or disconnect with null",
    request_body = crate::reading_routes::MarginaliaConnectionBody,
    responses(
        (status = 200, description = "The `MarginaliaStatus` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_marginalia_post() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/items/{item_key}/marginalia",
    summary = "Send a newsletter item to Marginalia, or find it there if sent before; dry_run contacts nothing",
    params(("item_key" = String, Path, description = "`<message id>:<index>`")),
    request_body = crate::reading_routes::MarginaliaSendBody,
    responses(
        (status = 200, description = "The `MarginaliaSend` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_marginalia_send() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/reading/marginalia/highlights",
    summary = "Read back highlights made in Marginalia on one sent item, or every sent item",
    request_body = crate::reading_routes::MarginaliaSyncBody,
    responses(
        (status = 200, description = "The `MarginaliaSync` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_reading_marginalia_sync() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/assistant/availability",
    summary = "Whether the assistant can run, on which model, and whether conversations leave this machine",
    responses(
        (status = 200, description = "The `AssistantAvailability` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_availability() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/assistant/models",
    summary = "The models the assistant can be set to, which can be picked now and why not, and the one in use",
    responses(
        (status = 200, description = "The `AssistantModels` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_models() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/assistant/model",
    summary = "Set the model the assistant uses from its next message, for every conversation; refused for a model outside the list, without its key, or off this machine while the cloud setting is off",
    request_body = crate::assistant_routes::AssistantModelBody,
    responses(
        (status = 200, description = "The `AssistantModelChange` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_set_model() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/assistant/conversations",
    summary = "Assistant conversations, most recently active first",
    params(("limit" = Option<u32>, Query, description = "At most this many (default 50)")),
    responses(
        (status = 200, description = "The `AssistantConversations` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_list() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/assistant/conversations",
    summary = "Send a message to the assistant; returns once the turn starts. Follow AssistantUpdated events",
    request_body = crate::assistant_routes::AssistantSendBody,
    responses(
        (status = 200, description = "The `AssistantConversation` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_send() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/assistant/conversations/{id}",
    summary = "One assistant conversation, with what waits for the user",
    params(("id" = String, Path, description = "Conversation id")),
    responses(
        (status = 200, description = "The `AssistantConversation` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_get() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/assistant/conversations/{id}/steps/{call_id}/rows",
    summary = "Every row one assistant step's stored result lists, up to 500",
    params(
        ("id" = String, Path, description = "Conversation id"),
        ("call_id" = String, Path, description = "The step's tool call id"),
        ("seq" = i64, Query, description = "The seq of the assistant message that declared the call")
    ),
    responses(
        (status = 200, description = "The `AssistantStepRows` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_step_rows() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/assistant/conversations/{id}/decide",
    summary = "Approve, reject or answer calls the assistant is waiting on; approving runs exactly the call shown",
    params(("id" = String, Path, description = "Conversation id")),
    request_body = crate::assistant_routes::AssistantDecideBody,
    responses(
        (status = 200, description = "The `AssistantConversation` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_decide() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/assistant/conversations/{id}/cancel",
    summary = "Stop a running turn, or close what is waiting without running it",
    params(("id" = String, Path, description = "Conversation id")),
    responses(
        (status = 200, description = "The `AssistantConversation` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_cancel() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/assistant/conversations/{id}/delete",
    summary = "Delete a conversation and its transcript; dry_run says what would go",
    params(("id" = String, Path, description = "Conversation id")),
    request_body = crate::assistant_routes::AssistantDeleteBody,
    responses(
        (status = 200, description = "The `AssistantDelete` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_delete() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/assistant/conversations/{id}/auto-approve",
    summary = "Let reversible changes run without asking in this conversation; sending, deleting, trash, spam and rules still ask",
    params(("id" = String, Path, description = "Conversation id")),
    request_body = crate::assistant_routes::AssistantAutoApproveBody,
    responses(
        (status = 200, description = "The `AssistantConversation` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_assistant_auto_approve() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/updates",
    summary = "The Notices digest: one line per source in Needs a look, Changed and Routine, at the latest cut or a past one, plus what arrived since",
    params(
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("cut" = Option<String>, Query, description = "A past cut, RFC3339; the latest when omitted"),
        ("mark_seen" = Option<bool>, Query, description = "Record that Notices was opened"),
        ("expired" = Option<bool>, Query, description = "List every update past its window"),
    ),
    responses(
        (status = 200, description = "The `UpdatesDigest` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_updates_digest() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/updates/let-go",
    summary = "Let go of a digest or one of its sources: exactly the cut's updates leave Notices, archived only when no other mode holds them (dry_run previews; selection_token pins the run to the preview)",
    request_body = crate::updates_routes::UpdatesLetGoBody,
    responses(
        (status = 200, description = "The `UpdatesLetGo` variant, with the undo id", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_updates_let_go() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/updates/sources",
    summary = "Tune a Notices source: every digest, changes only, muted or breakthrough (dry_run previews)",
    request_body = crate::updates_routes::UpdateSourceBody,
    responses(
        (status = 200, description = "The `UpdateSource` variant, with the prior setting for undo", body = ResponseData),
        (status = 400, description = "No source named"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_updates_source() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/todos/catchup",
    summary = "Keep or let go in the catch-up; let_go_all takes every row still waiting (dry_run previews)",
    request_body = crate::todo_routes::TodoCatchupBody,
    responses(
        (status = 200, description = "The `TodoChange` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_todos_catchup_set() {}

/// Body of `POST /api/v1/mail/places/{place}/sweep`.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct SweepPlaceBody {
    /// Omitted: every account.
    account_id: Option<String>,
    /// Only this sender's bundle.
    sender_email: Option<String>,
    /// Preview only; nothing is archived.
    dry_run: Option<bool>,
    /// From the dry run's preview; required unless `dry_run`. The sweep
    /// archives only what that preview listed.
    preview_token: Option<String>,
}

/// Body of `POST /api/v1/mail/messages/pin`.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct PinMessagesBody {
    message_ids: Vec<String>,
    pinned: bool,
}

/// Body of `POST /api/v1/mail/senders/kind`.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
struct SenderKindBody {
    account_id: String,
    sender_email: String,
    /// `null` or omitted: back to automatic.
    kind: Option<mxr_protocol::SenderKindData>,
}

/// Newsletters or Notices, bundled by sender, with the reason for each.
#[utoipa::path(
    get,
    path = "/api/v1/mail/places/{place}",
    summary = "List a place (Newsletters or Notices) as bundles by sender",
    params(
        ("place" = String, Path, description = "`reading` or `paper-trail`"),
        ("account" = Option<String>, Query, description = "Account id; omitted covers every account"),
        ("sender" = Option<String>, Query, description = "Only this sender's bundle"),
        ("limit" = Option<u32>, Query, description = "Bundles per page (default 50)"),
        ("offset" = Option<u32>, Query, description = "Bundles to skip"),
        ("messages_per_bundle" = Option<u32>, Query, description = "Messages listed per bundle (default 20)"),
        ("message_offset" = Option<u32>, Query, description = "Messages to skip in each bundle, for paging one sender"),
    ),
    responses(
        (status = 200, description = "The `Place` variant", body = ResponseData),
        (status = 400, description = "Unknown place or bad account id"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_place_list() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/places/{place}/sweep",
    summary = "Archive everything unpinned in a place or one sender's bundle (dry_run previews)",
    params(("place" = String, Path, description = "`reading` or `paper-trail`")),
    request_body = SweepPlaceBody,
    responses(
        (
            status = 200,
            description = "The `PlaceSwept` variant: the preview, and the archive job unless dry_run",
            body = ResponseData
        ),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_place_sweep() {}

#[utoipa::path(
    get,
    path = "/api/v1/mail/messages/{message_id}/kind",
    summary = "Why a message is where it is: its kind, rule and reason",
    params(("message_id" = String, Path, description = "Message id")),
    responses(
        (status = 200, description = "The `MessageKind` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_message_kind() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/messages/pin",
    summary = "Pin or unpin messages so a sweep leaves them where they are",
    request_body = PinMessagesBody,
    responses(
        (status = 200, description = "The `MessagesPinned` variant", body = ResponseData),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_messages_pin() {}

#[utoipa::path(
    post,
    path = "/api/v1/mail/senders/kind",
    summary = "Move a sender to people, Newsletters, Notices or screened out, or back to automatic",
    request_body = SenderKindBody,
    responses(
        (
            status = 200,
            description = "The `SenderKindSet` variant, with the previous kind for undo",
            body = ResponseData
        ),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn mail_sender_kind() {}

#[utoipa::path(post, path = "/api/v1/mail/compose/session", request_body = ComposeSessionStartRequest, responses((status = 200, description = "Compose session result", body = ComposeSessionResponse), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 422, description = "Invalid compose session", body = DraftConflictResponse)))]
#[allow(dead_code)]
fn compose_session_start() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/audience", request_body = ComposeSessionAudienceRequest, responses((status = 200, description = "Reply audience preview or updated compose session", body = ComposeSessionResponse), (status = 400, description = "Invalid draft identity or unsupported compose content", body = DraftConflictResponse), (status = 401, description = "Missing or invalid bridge token"), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 422, description = "Invalid compose session", body = DraftConflictResponse)))]
#[allow(dead_code)]
fn compose_session_audience() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/refresh", request_body = ComposeSessionPathRequest, responses((status = 200, description = "Compose session result", body = ComposeSessionResponse), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 422, description = "Invalid compose session", body = DraftConflictResponse)))]
#[allow(dead_code)]
fn compose_session_refresh() {}
#[utoipa::path(
    post,
    path = "/api/v1/mail/compose/session/restore",
    summary = "Restore compose session",
    request_body = ComposeSessionRestoreRequest,
    responses(
        (status = 200, description = "OK", body = ComposeSessionResponse),
        (status = 401, description = "Missing or invalid bridge token"),
        (
            status = 409,
            description = "The draft's body is a supplied HTML document, which the markdown \
                           compose editor cannot represent. Body carries `code: \
                           \"html_draft_not_editable\"` and `previewHtml` (the document \
                           verbatim, for read-only display). Retrying cannot succeed."
        )
    )
)]
#[allow(dead_code)]
fn compose_session_restore() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/update", request_body = ComposeSessionUpdateRequest, responses((status = 200, description = "Saved draft session", body = ComposeSessionResponse), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 422, description = "Invalid draft or unsupported daemon", body = DraftConflictResponse), (status = 500, description = "Daemon operation failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 502, description = "Bridge IPC failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 503, description = "Daemon connection failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 504, description = "Daemon request timed out; may carry an accepted draft revision", body = DraftConflictResponse), (status = 401, description = "Missing bridge token")))]
#[allow(dead_code)]
fn compose_session_update() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/send", summary = "Send compose session", request_body = ComposeSessionSendRequest, responses((status = 400, description = "Local recovery requires explicit canonical reopen", body = DraftConflictResponse), (status = 200, description = "Sent compose session", body = ComposeSessionSendResponse), (status = 404, description = "`only_if_held` was set and the hold is gone; nothing was sent"), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 401, description = "Missing bridge token")))]
#[allow(dead_code)]
fn compose_session_send() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/safety-check", summary = "Run the pre-send safety report for a compose session", request_body = ComposeSessionSendRequest, responses((status = 400, description = "Local recovery requires explicit canonical reopen", body = DraftConflictResponse), (status = 200, description = "Compose safety report", body = ComposeSafetyReportResponse), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 401, description = "Missing bridge token")))]
#[allow(dead_code)]
fn compose_session_safety_check() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/collaborators", summary = "Suggest maybe-include recipients for a compose session", request_body = ComposeSessionSendRequest, responses((status = 200, description = "Suggested recipients", body = CollaboratorSuggestionsResponse), (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn compose_session_collaborators() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/save", request_body = ComposeSessionSendRequest, responses((status = 400, description = "Local recovery requires explicit canonical reopen", body = DraftConflictResponse), (status = 200, description = "Saved draft session", body = SavedDraftResponse), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 422, description = "Invalid draft or unsupported daemon", body = DraftConflictResponse), (status = 500, description = "Daemon operation failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 502, description = "Bridge IPC failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 503, description = "Daemon connection failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 504, description = "Daemon request timed out; may carry an accepted draft revision", body = DraftConflictResponse), (status = 401, description = "Missing bridge token")))]
#[allow(dead_code)]
fn compose_session_save() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/schedule", request_body = ComposeSessionScheduleRequest, responses((status = 400, description = "Local recovery requires explicit canonical reopen", body = DraftConflictResponse), (status = 200, description = "Saved draft session", body = ScheduledComposeResponse), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 422, description = "Invalid draft or unsupported daemon", body = DraftConflictResponse), (status = 500, description = "Daemon operation failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 502, description = "Bridge IPC failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 503, description = "Daemon connection failed; may carry an accepted draft revision", body = DraftConflictResponse), (status = 504, description = "Daemon request timed out; may carry an accepted draft revision", body = DraftConflictResponse), (status = 401, description = "Missing bridge token")))]
#[allow(dead_code)]
fn compose_session_schedule() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/attachment", request_body = crate::request_types::ComposeSessionAttachmentRequest, responses((status = 200, description = "Bounded upload declaration, chunk acknowledgement, or finalized owner revision", body = crate::request_types::ComposeAttachmentResponse), (status = 409, description = "Stale owner revision"), (status = 422, description = "Invalid declaration, chunk, integrity or unsupported daemon")))]
#[allow(dead_code)]
fn compose_session_attachment() {}
#[utoipa::path(post, path = "/api/v1/mail/compose/session/discard", request_body = ComposeSessionPathRequest, responses((status = 200, description = "Compose session result", body = DiscardedComposeResponse), (status = 409, description = "Stale draft revision; preserve unsent text", body = DraftConflictResponse), (status = 422, description = "Invalid compose session", body = DraftConflictResponse)))]
#[allow(dead_code)]
fn compose_session_discard() {}

#[utoipa::path(get, path = "/api/v1/platform/rules", summary = "List rules",
    responses((status = 200, description = "Configured rules", body = RulesListResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rules_list() {}

#[utoipa::path(get, path = "/api/v1/platform/rules/detail", summary = "Rule detail",
    params(("rule" = String, Query)),
    responses((status = 200, description = "Rule JSON definition", body = RuleObjectResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_detail() {}

#[utoipa::path(get, path = "/api/v1/platform/rules/form", summary = "Rule form payload",
    params(("rule" = String, Query)),
    responses((status = 200, description = "Editable rule form payload", body = RuleFormResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_form() {}

#[utoipa::path(get, path = "/api/v1/platform/rules/history", summary = "Rule history",
    params(("rule" = String, Query)),
    responses((status = 200, description = "Rule execution history entries", body = RuleHistoryResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_history() {}

#[utoipa::path(get, path = "/api/v1/platform/rules/dry-run", summary = "Dry-run rules",
    params(("rule" = String, Query)),
    responses((status = 200, description = "Rule dry-run matches", body = RuleDryRunResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_dry_run() {}

#[utoipa::path(post, path = "/api/v1/platform/rules/upsert", summary = "Create or update rule",
    request_body = crate::request_types::UpsertRuleRequest,
    responses((status = 200, description = "Saved rule definition", body = RuleObjectResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_upsert() {}

#[utoipa::path(post, path = "/api/v1/platform/rules/upsert-form", summary = "Create or update rule from form",
    request_body = crate::request_types::UpsertRuleFormRequest,
    responses((status = 200, description = "Saved rule definition", body = RuleObjectResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_upsert_form() {}

#[utoipa::path(post, path = "/api/v1/platform/rules/treatment", summary = "Preview or apply account-scoped sorting",
    request_body = crate::RuleTreatmentRequest,
    responses((status = 200, description = "Rule treatment preview or result", body = mxr_protocol::RuleTreatmentPreviewData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_treatment() {}

#[utoipa::path(post, path = "/api/v1/platform/rules/delete", summary = "Delete rule",
    request_body = crate::request_types::DeleteRuleRequest,
    responses((status = 200, description = "Rule deleted", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_delete() {}

#[utoipa::path(get, path = "/api/v1/platform/saved-searches", summary = "List saved searches",
    responses((status = 200, description = "The `SavedSearches` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn saved_searches_list() {}

#[utoipa::path(post, path = "/api/v1/platform/saved-searches/create", summary = "Create saved search",
    request_body = crate::CreateSavedSearchBody,
    responses((status = 200, description = "Created saved search or acknowledgement", body = SavedSearchMutationResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn saved_searches_create() {}

#[utoipa::path(post, path = "/api/v1/platform/saved-searches/update", summary = "Patch a saved search by name",
    request_body = crate::UpdateSavedSearchBody,
    responses((status = 200, description = "Updated saved search or acknowledgement", body = SavedSearchMutationResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn saved_searches_update() {}

#[utoipa::path(post, path = "/api/v1/platform/saved-searches/delete", summary = "Delete saved search",
    request_body = crate::DeleteSavedSearchBody,
    responses((status = 200, description = "Saved search deleted", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn saved_searches_delete() {}

#[utoipa::path(post, path = "/api/v1/platform/saved-searches/run", summary = "Run saved search",
    request_body = crate::routes_v6::RunSavedSearchBody,
    responses((status = 200, description = "The `SearchResults` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn saved_searches_run() {}

#[utoipa::path(get, path = "/api/v1/platform/saved-searches/unread-counts", summary = "Unread match counts per saved search",
    responses((status = 200, description = "The `SavedSearchUnreadCounts` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn saved_searches_unread_counts() {}

#[utoipa::path(get, path = "/api/v1/platform/accounts", summary = "List runtime accounts",
    responses((status = 200, description = "Runtime accounts inventory", body = AccountsListResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn accounts_list() {}

#[utoipa::path(get, path = "/api/v1/platform/accounts/config", summary = "List configured accounts",
    responses((status = 200, description = "The `AccountsConfig` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn accounts_config() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/test", summary = "Test account connectivity",
    request_body = mxr_protocol::AccountConfigData,
    responses((status = 200, description = "Account connectivity check result", body = AccountOperationResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_test() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/discover", summary = "Find an address's provider and mail servers",
    request_body = crate::request_types::DiscoverAccountRequest,
    responses((status = 200, description = "What mxr could work out from the address", body = AccountDiscoveryResponse),
              (status = 400, description = "Not a full email address"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_discover() {}

#[utoipa::path(get, path = "/api/v1/platform/apps", summary = "List the other mxr apps the computer that runs mxr can use",
    responses((status = 200, description = "The name of the computer that runs mxr, and each app with its state there", body = CompanionAppsResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn companion_apps_list() {}

#[utoipa::path(post, path = "/api/v1/platform/apps/install", summary = "Start installing another mxr app",
    request_body = crate::request_types::InstallCompanionAppRequest,
    responses((status = 200, description = "Every app, with the chosen one installing. List the apps to follow it", body = CompanionAppsResponse),
              (status = 422, description = "The computer that runs mxr cannot install the app from mxr"),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn companion_app_install() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/upsert", summary = "Create or update account",
    request_body = mxr_protocol::AccountConfigData,
    responses((status = 200, description = "Account upsert result", body = AccountOperationResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_upsert() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/default", summary = "Set default account",
    request_body = crate::request_types::SetDefaultAccountRequest,
    responses((status = 200, description = "Default account update result", body = AccountOperationResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_set_default() {}

#[utoipa::path(delete, path = "/api/v1/platform/accounts/{key}", summary = "Remove account",
    params(
        ("key" = String, Path),
        ("purge_local_data" = Option<bool>, Query),
        ("dry_run" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `AccountOperation` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_remove() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/{key}/disable", summary = "Disable account",
    params(("key" = String, Path)),
    responses((status = 200, description = "The `AccountOperation` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_disable() {}
#[utoipa::path(
    post,
    path = "/api/v1/platform/accounts/{key}/identity",
    summary = "Set an account's colour and tag",
    params(("key" = String, Path, description = "The account's config key, such as `work`")),
    request_body = crate::routes_v6::SetAccountIdentityBody,
    responses(
        (status = 200, description = "The `AccountOperation` variant. When the daemon refuses a tag (malformed, or held by another account), `result.ok` is false and `result.save.detail` says why; nothing is saved", body = ResponseData),
        (status = 422, description = "The body doesn't match the shape: a colour outside the eight slots, or a field of the wrong type"),
        (status = 401, description = "Missing or invalid bridge token")
    )
)]
#[allow(dead_code)]
fn account_identity() {}
#[utoipa::path(get, path = "/api/v1/platform/accounts/{account_id}/addresses", summary = "List account addresses",
    params(("account_id" = String, Path)),
    responses((status = 200, description = "The `AccountAddresses` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_addresses_list() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/{account_id}/addresses", summary = "Add account address",
    params(("account_id" = String, Path)),
    request_body = crate::routes_v6::AddAddressBody,
    responses((status = 200, description = "The `AccountAddresses` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_addresses_add() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/{account_id}/addresses/remove", summary = "Remove account address",
    params(("account_id" = String, Path)),
    request_body = crate::routes_v6::RemoveAddressBody,
    responses((status = 200, description = "The `AccountAddresses` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_addresses_remove() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/{account_id}/addresses/primary", summary = "Set primary account address",
    params(("account_id" = String, Path)),
    request_body = crate::routes_v6::EmailBody,
    responses((status = 200, description = "The `AccountAddresses` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn account_addresses_primary() {}

#[utoipa::path(post, path = "/api/v1/platform/auth/sessions/start", summary = "Start OAuth session",
    request_body = crate::request_types::StartAuthSessionRequest,
    responses((status = 200, description = "Started auth session", body = AuthSessionResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn auth_session_start() {}

#[utoipa::path(get, path = "/api/v1/platform/auth/sessions/{session_id}", summary = "Get OAuth session",
    params(("session_id" = String, Path)),
    responses((status = 200, description = "Auth session state", body = AuthSessionResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn auth_session_get() {}

#[utoipa::path(post, path = "/api/v1/platform/auth/sessions/{session_id}/cancel", summary = "Cancel OAuth session",
    params(("session_id" = String, Path)),
    responses((status = 200, description = "Cancelled auth session", body = AuthSessionResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn auth_session_cancel() {}

#[utoipa::path(post, path = "/api/v1/platform/auth/sessions/{session_id}/complete", summary = "Complete OAuth session",
    params(("session_id" = String, Path)),
    request_body = crate::request_types::CompleteAuthSessionRequest,
    responses((status = 200, description = "Completed auth session", body = AuthSessionResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn auth_session_complete() {}

#[utoipa::path(get, path = "/api/v1/platform/subscriptions", summary = "List subscriptions",
    params(("account" = Option<String>, Query)),
    responses((status = 200, description = "Detected mailing list subscriptions", body = SubscriptionsListResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn subscriptions_list() {}

#[utoipa::path(get, path = "/api/v1/platform/llm/status", summary = "LLM provider status",
    responses((status = 200, description = "LLM runtime status snapshot", body = LlmStatusResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn llm_status() {}

#[utoipa::path(get, path = "/api/v1/platform/llm/config", summary = "Get LLM configuration",
    responses((status = 200, description = "Active LLM configuration", body = LlmConfigResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn llm_config_get() {}

#[utoipa::path(post, path = "/api/v1/platform/llm/config", summary = "Update LLM configuration",
    request_body = crate::request_types::LlmConfigRequest,
    responses((status = 200, description = "Updated LLM configuration", body = LlmConfigResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn llm_config_update() {}

#[utoipa::path(get, path = "/api/v1/platform/notifications/chimes", summary = "Get the notification chime setting",
    responses((status = 200, description = "The `NotificationChimes` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn notification_chimes_get() {}

#[utoipa::path(post, path = "/api/v1/platform/notifications/chimes", summary = "Change fields of the notification chime setting",
    request_body = mxr_protocol::NotificationChimesPatchData,
    responses((status = 200, description = "The `NotificationChimes` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn notification_chimes_update() {}

#[utoipa::path(get, path = "/api/v1/platform/keymap", summary = "Every key in every client, with the person's keys.toml applied",
    responses((status = 200, description = "The `Keymap` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn platform_keymap_get() {}

#[utoipa::path(post, path = "/api/v1/platform/keymap", summary = "Change keys.toml: an action's keys or the single-key switch (dry_run previews)",
    request_body = crate::keymap_routes::KeysUpdateBody,
    responses((status = 200, description = "The `KeysUpdate` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn platform_keymap_update() {}

#[utoipa::path(get, path = "/api/v1/platform/semantic/status", summary = "Semantic index status",
    responses((status = 200, description = "Semantic index status snapshot", body = SemanticStatusResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn semantic_status() {}

#[utoipa::path(post, path = "/api/v1/platform/semantic/reindex", summary = "Reindex semantic search",
    responses((status = 200, description = "Semantic reindex queued", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn semantic_reindex() {}

#[utoipa::path(post, path = "/api/v1/platform/semantic/enable", summary = "Enable semantic search",
    request_body = crate::routes_v6::EnableSemanticBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn semantic_enable() {}

#[utoipa::path(post, path = "/api/v1/platform/semantic/profiles/install", summary = "Install semantic profile",
    request_body = crate::routes_v6::ProfileBody,
    responses((status = 200, description = "The `SemanticProfileInstalled` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn semantic_profile_install() {}

#[utoipa::path(post, path = "/api/v1/platform/semantic/profiles/use", summary = "Use semantic profile",
    request_body = crate::routes_v6::ProfileBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn semantic_profile_use() {}

#[utoipa::path(post, path = "/api/v1/platform/semantic/backfill", summary = "Backfill semantic chunks",
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn semantic_backfill() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/wrapped", summary = "Wrapped analytics",
    params(
        ("account_id" = Option<String>, Query),
        ("since_unix" = i64, Query),
        ("until_unix" = i64, Query),
        ("label" = Option<String>, Query)
    ),
    responses((status = 200, description = "The `Wrapped` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_wrapped() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/storage-breakdown", summary = "Storage breakdown",
    params(
        ("account_id" = Option<String>, Query),
        ("group_by" = Option<String>, Query, description = "sender, mimetype, mime, or label"),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `StorageBreakdown` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_storage_breakdown() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/largest-messages", summary = "Largest messages",
    params(
        ("account_id" = Option<String>, Query),
        ("since_days" = Option<u32>, Query),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `LargestMessages` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_largest_messages() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/stale-threads", summary = "Stale threads",
    params(
        ("account_id" = Option<String>, Query),
        ("perspective" = Option<String>, Query, description = "mine, user, theirs, or counterparty"),
        ("older_than_days" = Option<u32>, Query),
        ("within_days" = Option<u32>, Query),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `StaleThreads` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_stale_threads() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/contact-asymmetry", summary = "Contact asymmetry",
    params(
        ("account_id" = Option<String>, Query),
        ("min_inbound" = Option<u32>, Query),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `ContactAsymmetry` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_contact_asymmetry() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/contact-decay", summary = "Contact decay",
    params(
        ("account_id" = Option<String>, Query),
        ("threshold_days" = Option<u32>, Query),
        ("max_lookback_days" = Option<u32>, Query),
        ("limit" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `ContactDecay` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_contact_decay() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/response-time", summary = "Response-time analytics",
    params(
        ("account_id" = Option<String>, Query),
        ("direction" = Option<String>, Query, description = "they_replied, outgoing, i_replied, or incoming"),
        ("counterparty" = Option<String>, Query),
        ("since_days" = Option<u32>, Query)
    ),
    responses((status = 200, description = "The `ResponseTime` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_response_time() {}

#[utoipa::path(post, path = "/api/v1/platform/analytics/refresh-contacts", summary = "Refresh contacts",
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_refresh_contacts() {}

#[utoipa::path(post, path = "/api/v1/platform/analytics/rebuild", summary = "Rebuild analytics",
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_rebuild() {}

#[utoipa::path(get, path = "/api/v1/platform/analytics/cadence-drift", summary = "Watched contacts past their usual cadence",
    params(("account" = Option<String>, Query)),
    responses((status = 200, description = "The `CadenceDriftList` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn analytics_cadence_drift() {}

#[utoipa::path(get, path = "/api/v1/platform/cadence/watch", summary = "List the cadence watchlist",
    params(("account" = Option<String>, Query)),
    responses((status = 200, description = "The `CadenceWatchList` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn cadence_watch_list() {}

#[utoipa::path(post, path = "/api/v1/platform/cadence/watch", summary = "Add a contact to the cadence watchlist",
    request_body = crate::insight_routes::WatchCadenceBody,
    responses((status = 200, description = "Added to cadence watchlist", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn cadence_watch() {}

#[utoipa::path(post, path = "/api/v1/platform/cadence/unwatch", summary = "Remove a contact from the cadence watchlist",
    request_body = crate::insight_routes::UnwatchCadenceBody,
    responses((status = 200, description = "Removed from cadence watchlist", body = OkResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn cadence_unwatch() {}

#[utoipa::path(get, path = "/api/v1/mail/messages/{message_id}/body", summary = "Get message body",
    params(("message_id" = String, Path)),
    responses((status = 200, description = "The `Body` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_message_body() {}

#[utoipa::path(get, path = "/api/v1/mail/messages/{message_id}/html-images", summary = "List HTML-linked image assets",
    params(
        ("message_id" = String, Path),
        ("allow_remote" = Option<bool>, Query)
    ),
    responses((status = 200, description = "The `HtmlImageAssets` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_message_html_images() {}

#[utoipa::path(get, path = "/api/v1/mail/messages/{message_id}/inline-image", summary = "Bytes of one inline (cid:) image, by its HTML src",
    params(
        ("message_id" = String, Path),
        ("source" = String, Query, description = "HTML src value, e.g. cid:logo@example.com")
    ),
    responses(
        (status = 200, description = "Raw inline image bytes", content_type = "application/octet-stream", body = Vec<u8>),
        (status = 304, description = "Not modified (ETag match)"),
        (status = 401, description = "Missing or invalid bridge token")
    ))]
#[allow(dead_code)]
fn mail_message_inline_image() {}

#[utoipa::path(get, path = "/api/v1/mail/messages/{message_id}/headers", summary = "Raw RFC headers",
    params(("message_id" = String, Path)),
    responses((status = 200, description = "The `Headers` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_message_raw_headers() {}

#[utoipa::path(post, path = "/api/v1/mail/messages/{message_id}/flags", summary = "Set message flags bitmask",
    params(("message_id" = String, Path)),
    request_body = crate::routes_v6::SetFlagsBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_message_set_flags() {}

#[utoipa::path(post, path = "/api/v1/mail/export-search", summary = "Export all threads matching a search",
    request_body = crate::routes_v6::ExportSearchBody,
    responses((status = 200, description = "The `ExportedSearch` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_export_search() {}

#[utoipa::path(get, path = "/api/v1/mail/drafts/orphaned", summary = "List orphaned mid-send drafts",
    responses((status = 200, description = "The `OrphanedDrafts` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_drafts_orphaned_list() {}
#[utoipa::path(get, path = "/api/v1/mail/drafts/sync-status", params(("account" = Option<String>, Query)), responses((status = 200, description = "List provider sync status for saved drafts", body = ResponseData), (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_drafts_sync_status_list() {}
#[utoipa::path(get, path = "/api/v1/mail/drafts/{draft_id}/sync-status", params(("draft_id" = String, Path)), responses((status = 200, description = "Get provider sync status for one saved draft", body = ResponseData), (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_draft_sync_status() {}
#[utoipa::path(post, path = "/api/v1/mail/drafts/{draft_id}/retry-sync", params(("draft_id" = String, Path)), responses((status = 200, description = "Retry syncing one saved draft to its mail provider", body = ResponseData), (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_draft_retry_sync() {}
#[utoipa::path(post, path = "/api/v1/mail/drafts/{draft_id}/resolve-conflict", params(("draft_id" = String, Path)), request_body = crate::routes_v6::ResolveDraftConflictBody, responses((status = 200, description = "Resolved draft or deletion acknowledgement", body = ResponseData), (status = 409, description = "Stale revision", body = DraftConflictResponse)))]
#[allow(dead_code)]
fn mail_draft_resolve_conflict() {}
#[utoipa::path(post, path = "/api/v1/mail/drafts/save-local", request_body = mxr_core::Draft, responses((status = 200, description = "Canonical saved draft", body = ResponseData), (status = 409, description = "Stale revision", body = DraftConflictResponse), (status = 422, description = "Invalid draft or legacy daemon", body = DraftConflictResponse)))]
#[allow(dead_code)]
fn mail_drafts_save_local() {}
#[utoipa::path(post, path = "/api/v1/mail/drafts/{draft_id}/reset-orphan", summary = "Reset orphaned sending draft",
    params(("draft_id" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_drafts_reset_orphan() {}
#[utoipa::path(get, path = "/api/v1/mail/send-outcomes/{operation_id}", params(("operation_id" = String, Path), ("account_id" = String, Query, description = "Owning account ID")), responses((status = 200, description = "Durable send outcome", body = ResponseData), (status = 401, description = "Missing bridge token")))]
#[allow(dead_code)]
fn mail_send_outcome() {}

#[utoipa::path(post, path = "/api/v1/mail/send-outcomes/{operation_id}/recover", params(("operation_id" = String, Path), ("account_id" = String, Query)), request_body = crate::routes_v6::RecoverSendBody, responses((status = 200, description = "Evidence-bound recovery preview or resumed original operation", body = ResponseData)))]
#[allow(dead_code)]
fn mail_recover_send_outcome() {}
#[utoipa::path(post, path = "/api/v1/mail/drafts/{draft_id}/send-stored", params(("draft_id" = String, Path), ("operation_id" = String, Query, description = "Retained reviewed send operation"), ("expected_revision" = i64, Query, description = "Reviewed draft revision"), ("managed_attachments_reviewed" = Option<bool>, Query, description = "True only after reviewing current managed attachment metadata; defaults false")), responses((status = 200, description = "Send receipt or outcome", body = ResponseData), (status = 401, description = "Missing bridge token")))]
#[allow(dead_code)]
fn mail_drafts_send_stored() {}
#[utoipa::path(delete, path = "/api/v1/mail/drafts/{draft_id}/stored", params(("draft_id" = String, Path), ("expected_revision" = i64, Query, description = "Revision from the deletion preview")), responses((status = 200, description = "Draft deleted", body = ResponseData), (status = 409, description = "Stale revision", body = DraftConflictResponse), (status = 422, description = "Legacy daemon", body = DraftConflictResponse)))]
#[allow(dead_code)]
fn mail_drafts_delete_stored() {}
#[utoipa::path(get, path = "/api/v1/mail/signatures", summary = "List signatures",
    responses((status = 200, description = "The `Signatures` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_signatures_list() {}

#[utoipa::path(post, path = "/api/v1/mail/signatures", summary = "Create or update signature",
    request_body = crate::routes_v6::SetSignatureBody,
    responses((status = 200, description = "The `Signature` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_signatures_upsert() {}

#[utoipa::path(get, path = "/api/v1/mail/signature-defaults", summary = "List signature defaults",
    responses((status = 200, description = "The `SignatureDefaults` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_signature_defaults_list() {}

#[utoipa::path(post, path = "/api/v1/mail/signatures/default", summary = "Set default signature",
    request_body = crate::routes_v6::SetSignatureDefaultBody,
    responses((status = 200, description = "The `SignatureData` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_signature_default_set() {}

#[utoipa::path(post, path = "/api/v1/mail/signatures/default/clear", summary = "Clear default signature",
    request_body = crate::routes_v6::ClearSignatureDefaultBody,
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_signature_default_clear() {}

#[utoipa::path(post, path = "/api/v1/mail/signatures/resolve", summary = "Resolve signature for compose",
    request_body = crate::routes_v6::ResolveSignatureBody,
    responses((status = 200, description = "The `ResolvedSignature` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_signature_resolve() {}

#[utoipa::path(delete, path = "/api/v1/mail/signatures/{name}", summary = "Delete signature",
    params(("name" = String, Path)),
    responses((status = 200, description = "Ack", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn mail_signatures_delete() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/authorize", summary = "Authorize or re-authorize account config",
    request_body = crate::routes_v6::AuthorizeAccountBody,
    responses((status = 200, description = "The `AccountOperation` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn platform_accounts_authorize() {}

#[utoipa::path(post, path = "/api/v1/platform/accounts/repair", summary = "Repair account credentials in local stores",
    request_body = mxr_protocol::AccountConfigData,
    responses((status = 200, description = "The `AccountOperation` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn platform_accounts_repair() {}

#[utoipa::path(get, path = "/api/v1/platform/voice", summary = "User voice profile for drafting",
    params(("account_id" = String, Query)),
    responses((status = 200, description = "The `UserVoice` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn platform_voice_get() {}

#[utoipa::path(post, path = "/api/v1/platform/voice/rebuild", summary = "Rebuild user voice profile from sent mail",
    params(("account_id" = String, Query)),
    responses((status = 200, description = "The `UserVoice` variant", body = ResponseData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn platform_voice_rebuild() {}

/// Registers the bearer-token security scheme so the Swagger UI "Authorize"
/// button works and so generated SDKs know the wire format.
struct BearerSecurity;

impl Modify for BearerSecurity {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi
            .components
            .get_or_insert_with(utoipa::openapi::Components::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("opaque")
                    .description(Some(
                        "Token from the `bridge-token` file in the active \
                         profile's config directory, or from \
                         `[bridge].token_path` / `MXR_BRIDGE_TOKEN_PATH` when \
                         either is set. Send via \
                         `Authorization: Bearer <token>` header. \
                         Browser WebSocket clients can use the \
                         `Sec-WebSocket-Protocol: bearer, <token>` subprotocol. \
                         The `?token=<token>` query string is accepted only by \
                         `/api/v1/events` for command-line WebSocket fallback.",
                    ))
                    .build(),
            ),
        );
    }
}

/// The bridge's OpenAPI document, built once. utoipa's generated schema
/// code for the large `Request`/`ResponseData` enums needs a stack frame of
/// several megabytes in debug builds, more than a Tokio worker's 2 MiB: the
/// daemon aborted with a stack overflow on startup when the enum grew. It is
/// built on a thread with room to spare and shared from then on.
fn build_openapi_spec() -> utoipa::openapi::OpenApi {
    std::thread::Builder::new()
        .name("openapi-spec".into())
        .stack_size(64 * 1024 * 1024)
        .spawn(ApiDoc::openapi)
        .expect("spawn the OpenAPI spec builder thread")
        .join()
        .expect("build the OpenAPI spec")
}

pub(crate) fn cached_spec_json() -> &'static axum::body::Bytes {
    SPEC_JSON.get_or_init(|| {
        let spec = build_openapi_spec();
        let json = serde_json::to_vec(&spec).expect("serialize OpenAPI spec");
        axum::body::Bytes::from(json)
    })
}

pub(crate) fn built_spec_json() -> Option<&'static axum::body::Bytes> {
    SPEC_JSON.get()
}

static SPEC_JSON: std::sync::OnceLock<axum::body::Bytes> = std::sync::OnceLock::new();

#[derive(serde::Serialize, utoipa::ToSchema)]
struct ArchiveErrorResponse {
    error: String,
    code: String,
    details: Option<serde_json::Value>,
}
#[utoipa::path(get, path = "/api/v1/mail/archive-operations/workspace", responses((status = 200, description = "Selected workspace and recovery generation", body = ResponseData), (status = 401, description = "Bridge authorization required", body = ArchiveErrorResponse), (status = 422, description = "Unsupported daemon", body = ArchiveErrorResponse), (status = 503, description = "Selected daemon unavailable", body = ArchiveErrorResponse), (status = 400, description = "Malformed Archive request", body = ArchiveErrorResponse), (status = 500, description = "Receipt persistence unavailable", body = ArchiveErrorResponse), (status = 502, description = "IPC response unavailable", body = ArchiveErrorResponse), (status = 504, description = "IPC response timed out", body = ArchiveErrorResponse)))]
#[allow(dead_code)]
fn archive_workspace() {}
#[utoipa::path(get, path = "/api/v1/mail/recovery/status", responses((status = 200, description = "Persistent restored-profile pause, held drafts and retired intentions", body = ResponseData), (status = 401, description = "Bridge authorization required", body = ArchiveErrorResponse), (status = 422, description = "Daemon does not support protocol 12 recovery", body = ArchiveErrorResponse)))]
#[allow(dead_code)]
fn recovery_status() {}
#[utoipa::path(post, path = "/api/v1/mail/recovery/activate", request_body = crate::routes_v6::RecoveryActivateBody, responses((status = 200, description = "Activation preview or result; old intentions are never replayed", body = ResponseData), (status = 409, description = "Workspace or generation changed", body = ArchiveErrorResponse), (status = 401, description = "Bridge authorization required", body = ArchiveErrorResponse)))]
#[allow(dead_code)]
fn recovery_activate() {}
#[utoipa::path(post, path = "/api/v1/mail/recovery/prepare-draft", request_body = crate::routes_v6::RecoveryPrepareBody, responses((status = 200, description = "Preview or creation of a new draft while the original remains held", body = ResponseData), (status = 409, description = "Workspace, generation, or draft revision changed", body = ArchiveErrorResponse), (status = 401, description = "Bridge authorization required", body = ArchiveErrorResponse)))]
#[allow(dead_code)]
fn recovery_prepare() {}
#[utoipa::path(post, path = "/api/v1/mail/archive-operations/preview", request_body = crate::routes_v6::ArchivePreviewBody, responses((status = 200, description = "Immutable Archive review", body = ResponseData), (status = 409, description = "Identity, workspace or selection conflict", body = ArchiveErrorResponse), (status = 401, description = "Bridge authorization required", body = ArchiveErrorResponse), (status = 422, description = "Unsupported daemon or policy", body = ArchiveErrorResponse), (status = 500, description = "Review persistence failed", body = ArchiveErrorResponse), (status = 503, description = "Selected daemon unavailable", body = ArchiveErrorResponse), (status = 400, description = "Malformed Archive request", body = ArchiveErrorResponse), (status = 502, description = "IPC response unavailable", body = ArchiveErrorResponse), (status = 504, description = "IPC response timed out", body = ArchiveErrorResponse)))]
#[allow(dead_code)]
fn archive_preview() {}
#[utoipa::path(post, path = "/api/v1/mail/archive-operations/submit", request_body = crate::routes_v6::ArchiveSubmitBody, responses((status = 200, description = "Durable acceptance or retained per-item outcome", body = ResponseData), (status = 409, description = "Identity, workspace or review conflict", body = ArchiveErrorResponse), (status = 401, description = "Bridge authorization required", body = ArchiveErrorResponse), (status = 422, description = "Unsupported daemon or policy", body = ArchiveErrorResponse), (status = 500, description = "Acceptance persistence failed", body = ArchiveErrorResponse), (status = 502, description = "Reply lost; query retained identity", body = ArchiveErrorResponse), (status = 503, description = "Selected daemon unavailable", body = ArchiveErrorResponse), (status = 504, description = "Reply timed out; query retained identity", body = ArchiveErrorResponse), (status = 400, description = "Malformed Archive request", body = ArchiveErrorResponse)))]
#[allow(dead_code)]
fn archive_submit() {}
#[utoipa::path(post, path = "/api/v1/mail/archive-operations/query", request_body = crate::routes_v6::ArchiveQueryBody, responses((status = 200, description = "Side-effect-free retained receipt", body = ResponseData), (status = 409, description = "Identity or workspace conflict", body = ArchiveErrorResponse), (status = 401, description = "Bridge authorization required", body = ArchiveErrorResponse), (status = 422, description = "Unsupported daemon or policy", body = ArchiveErrorResponse), (status = 503, description = "Selected daemon unavailable", body = ArchiveErrorResponse), (status = 400, description = "Malformed Archive request", body = ArchiveErrorResponse), (status = 500, description = "Receipt persistence unavailable", body = ArchiveErrorResponse), (status = 502, description = "IPC response unavailable", body = ArchiveErrorResponse), (status = 504, description = "IPC response timed out", body = ArchiveErrorResponse)))]
#[allow(dead_code)]
fn archive_query() {}

#[utoipa::path(post, path = "/api/v1/platform/rules/categories", summary = "Preview or apply complete category-rule reconciliation",
    request_body = crate::RuleCategoriesRequest,
    responses((status = 200, description = "Category rule reconciliation preview or result", body = mxr_protocol::RuleCategoriesPreviewData),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn rule_categories() {}

#[utoipa::path(get, path = "/api/v1/mail/categories/why", summary = "Explain category membership and rule provenance",
    params(
        ("message_id" = mxr_core::MessageId, Query),
        ("category_id" = mxr_core::CategoryId, Query)
    ),
    responses((status = 200, description = "Category membership explanation", body = CategoryWhyResponse),
              (status = 401, description = "Missing or invalid bridge token")))]
#[allow(dead_code)]
fn category_why() {}

#[utoipa::path(post, path = "/api/v1/mail/todos/{todo_id}/correct", summary = "Correct ownership, task status or details with safe undo", params(("todo_id" = String, Path)), request_body = crate::todo_routes::TodoCorrectionBody, responses((status = 200, description = "The `TodoChange` variant", body = ResponseData)))]
#[allow(dead_code)]
fn mail_todo_correct() {}
#[utoipa::path(post, path = "/api/v1/mail/todos/{todo_id}/correction/undo", summary = "Undo a correction unless the row has changed", params(("todo_id" = String, Path)), request_body = crate::todo_routes::TodoCorrectionUndoBody, responses((status = 200, description = "The `TodoChange` variant", body = ResponseData)))]
#[allow(dead_code)]
fn mail_todo_undo_correction() {}

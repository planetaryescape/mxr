#![cfg_attr(
    test,
    expect(
        clippy::panic,
        clippy::unwrap_used,
        reason = "handler tests use panic and unwrap for direct fixture failures"
    )
)]

mod account_config;
pub(crate) mod account_scope;
mod accounts;
pub(crate) mod activity;
mod admin;
mod alert_todos;
mod archive_ask;
mod archive_recovery;
mod arrival_item;
mod arrival_placement;
mod arrival_rules;
pub(crate) mod arrivals;
mod ask_assessments;
pub(crate) mod asks_llm;
mod asks_upgrade;
pub(crate) mod assessments;
mod assistant;
mod auth_sessions;
mod briefing;
mod cadence;
mod caldav;
pub(crate) mod calendar_events;
pub(crate) mod categories;
pub(crate) mod category_rules;
mod classifier_report;
mod classify_eval;
mod classify_eval_asks;
mod codes;
mod commitments;
mod commitments_extract;
pub(crate) mod compose_assist;
mod compose_corpus;
pub(crate) mod compose_eval;
pub(crate) mod compose_proposals;
mod compose_style_repair;
mod conversation_shape;
mod decision_log;
mod decisions_extract;
pub(crate) mod deferral;
pub(crate) mod deliveries;
mod desk;
mod desk_done;
mod desk_lanes;
mod desk_timers;
mod desk_undo;
pub(crate) mod diagnostics;
mod display_count;
pub(crate) use diagnostics as diagnostics_impl;
mod draft_attachments;
mod draft_compose;
mod draft_content;
mod draft_context;
mod draft_eval;
mod draft_output;
mod draft_preview;
mod draft_prompt;
mod draft_provenance;
mod draft_refine;
mod draft_sender;
pub(crate) mod draft_sync;
mod draft_voice;
mod error;
mod expert;
mod exports;
mod feature_gate;
mod folder_copy;
mod forward;
mod freshness;
mod gist_kind;
mod gist_numbers;
mod helpers;
mod home_projection;
mod humanizer;
pub(crate) mod importance_watch;
mod job_activity;
mod job_records;
pub(crate) mod job_recovery;
mod keymap;
mod label_group;
mod llm_routes;
pub(crate) mod local_read;
mod mail_kind;
mod mailbox;
pub(crate) use mailbox::{normalise_missing_utc_invites, rehydrate_attachment_only_invites};
mod mailbox_accounts;
pub(crate) mod messages;
mod messages_ack;
mod messages_drafts;
mod messages_text;
mod messages_view;
pub(crate) mod microsoft_todo;
mod microsoft_todo_cli;
pub(crate) mod mode_cache;
mod mode_done;
mod mode_guide;
mod mode_marks;
mod mode_rules;
mod mode_undo;
mod modes;
pub(crate) mod mutations;
mod neural_mode;
mod neural_parcel;
mod notifications;
mod now;
mod owed;
pub(crate) mod places;
mod platform;
mod promises;
mod provider_call;
pub(crate) mod provider_push;
mod rail;
pub(crate) mod reading;
mod reading_item_key;
mod record_amount;
pub(crate) mod record_subscriptions;
pub(crate) mod records;
mod recovery;
mod relationship_profile;
pub(crate) mod remote;
#[cfg(test)]
mod remote_tests;
mod reply_context;
pub(crate) mod reply_later;
mod reply_recipients;
mod request_metadata;
mod request_policy;
mod row_seen;
mod rule_forms;
pub(crate) mod rule_treatment;
mod rules;
mod runtime;
mod safety_llm;
mod safety_timing;
mod screener;
mod search_reindex;
pub(crate) mod selection_jobs;
pub(crate) mod send_recovery;
mod sender_context;
mod sender_view;
mod sent_mail;
mod signatures;
mod snippets;
mod status_helpers;
mod store_compaction;
pub(crate) use store_compaction::available_disk_bytes;
mod suggest_recipients;
pub(crate) mod summarize;
mod sweep_job;
mod thread_context;
mod thread_gist;
pub(crate) mod thread_gists;
mod thread_previews;
mod time;
mod todo_payment;
mod todo_resolution;
mod todo_timing;
mod todo_titles;
mod todo_view;
pub(crate) mod todos;
mod triage;
mod turn_units;
mod undo_policy;
mod undo_restore;
mod unsubscribe_plan;
mod update_schedule;
pub(crate) mod updates;
mod updates_digest;
mod user_voice;
mod whois;
mod workspace_owner;

use crate::state::AppState;
use cadence::{
    list_cadence_drift, list_cadence_watch, send_time_recommendation, unwatch_cadence,
    watch_cadence,
};
use decision_log::{get_decision, list_decision_log, rebuild_decision_log};
use exports::{handle_export_search, handle_export_thread};
use mxr_config::{DestructiveAction, MxrConfig, SafetyPolicy};
use mxr_core::provider::MailSyncProvider;
use mxr_core::types::Snoozed;
#[cfg(test)]
use mxr_core::types::UnsubscribeMethod;
use mxr_protocol::*;
#[cfg(test)]
use mxr_rules::{Conditions, FieldCondition, StringMatch};
use mxr_transport::PeerInfo;
use request_metadata::{request_account_id, request_account_key, request_kind};
use request_policy::{
    request_is_draft_only, request_is_read_only, request_requires_destructive_capability,
    request_requires_send_capability,
};
#[cfg(test)]
use rule_forms::parse_rule_condition_string;
use rule_forms::{
    build_rule_from_form, conditions_to_query, parse_rule_value, rule_actions_to_string,
    rule_to_form_data,
};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tracing::Instrument;

pub(crate) const HTML_ASSETS_DIR: &str = "_html_assets";

pub(crate) use account_config::config_account_id;
pub use account_config::{list_account_configs, repair_account_config};
pub(crate) use draft_sync::process_pending_draft_sync;
pub(crate) use helpers::should_fallback_to_tantivy;
pub use helpers::{dir_size_sync, file_size_sync, recent_log_lines_sync};
pub(crate) use mutations::{
    drain_search_reindex_pending, reconcile_provider_drafts, search_loop,
    send_stored_draft_reviewed_locked,
};
pub use status_helpers::{
    build_doctor_findings, doctor_data_stats, latest_successful_sync_at, no_error_findings,
};

pub(crate) use error::HandlerError;
use error::HandlerResult;
pub(crate) use reply_context::get_or_render_reply_context;
pub(crate) use request_policy::request_is_abandonable;

pub(crate) fn evict_idle_caches(state: &AppState) {
    state.history_cache.evict_idle();
    mail_kind::evict_idle_authored_cache();
    neural_mode::evict_idle();
    neural_parcel::evict_idle();
    state.store.evict_facets();
    {
        let mut reply_cache = state.reply_context_cache.lock();
        reply_cache.clear();
        reply_cache.shrink_to_fit();
    }
    let _ = state.wrapped_cache_has_entries();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpcLane {
    Hot,
    Bulk,
}

pub fn request_lane(req: &Request) -> IpcLane {
    match req {
        Request::ArchiveAsk { .. }
        | Request::AnswerFromRecords { fallback: true, .. }
        | Request::ExportRecords {
            attachments_dir: Some(_),
            dry_run: false,
            ..
        }
        | Request::CheckDraftSafety { .. }
        | Request::DraftCompose { .. }
        | Request::DraftRefine { .. }
        | Request::ComposeAssist { .. }
        | Request::DraftEval { .. }
        | Request::DraftEvalQuick
        | Request::ExtractDraftCommitments { .. }
        | Request::ExplainEntity { .. }
        | Request::FindExpert { .. }
        | Request::GetRecipientBriefing { .. }
        | Request::GetThreadBriefing { .. }
        | Request::GetThreadGist { .. }
        | Request::DetectPromises { .. }
        | Request::HumanizerRewrite { .. }
        | Request::HumanizerScore { .. }
        | Request::SuggestCollaborators { .. }
        | Request::SummarizeThread { .. }
        | Request::TriageSearch { .. } => IpcLane::Bulk,

        Request::DownloadAttachment { .. }
        | Request::SendTodoToMicrosoft { dry_run: false, .. }
        | Request::SyncMicrosoftTodos { .. }
        | Request::GetAttachmentTransferMetadata { .. }
        | Request::ReadAttachmentChunk { .. }
        | Request::ReadInlineImage { .. }
        | Request::PreviewDraftAttachment { .. }
        | Request::BeginDraftAttachment { .. }
        | Request::WriteDraftAttachmentChunk { .. }
        | Request::FinalizeDraftAttachment { .. }
        | Request::OpenAttachment { .. }
        | Request::SendDraft { .. }
        | Request::SendStoredDraft { .. }
        | Request::SyncNow { .. }
        | Request::SyncAll
        | Request::AuthorizeAccountConfig { .. }
        | Request::StartAuthSession { .. }
        | Request::CompleteAuthSession { .. }
        | Request::TestAccountConfig { .. }
        | Request::DiscoverAccountSettings { .. }
        | Request::UnsubscribePurge { .. }
        | Request::CommitUnsubscribePreview { .. } => IpcLane::Bulk,

        Request::RebuildAnalytics
        | Request::RebuildDecisionLog { .. }
        | Request::RebuildRelationshipProfile { .. }
        | Request::RebuildRelationshipProfiles { .. }
        | Request::RebuildUserVoice { .. }
        | Request::RecomputeLinkCounts
        | Request::CompactStore { .. }
        | Request::RefreshContacts
        | Request::BackfillCalendarInvites { .. }
        | Request::ReindexSemantic { .. }
        | Request::BackfillSemantic
        | Request::InstallSemanticProfile { .. }
        | Request::UseSemanticProfile { .. }
        | Request::EnableSemantic { .. } => IpcLane::Bulk,

        Request::GetHtmlImageAssets { allow_remote, .. } if *allow_remote => IpcLane::Bulk,

        Request::GenerateBugReport { .. } => IpcLane::Bulk,

        Request::PreviewSelection { .. } => IpcLane::Bulk,

        _ => IpcLane::Hot,
    }
}

pub async fn handle_request_with_peer(
    state: &Arc<AppState>,
    msg: &IpcMessage,
    peer: PeerInfo,
) -> IpcMessage {
    let response_data =
        match &msg.payload {
            IpcPayload::Request(req) => {
                let request = request_kind(req);
                let account_id_str = request_account_id(req)
                    .map_or_else(|| "-".to_string(), mxr_core::AccountId::as_str);
                let account_key = request_account_key(req).unwrap_or("-");
                let span = tracing::info_span!(
                    "ipc_request",
                    request_id = msg.id,
                    request,
                    account_id = account_id_str.as_str(),
                    account_key
                );
                let response =
                    match workspace_owner::validate(state, req, msg.expected_workspace.as_ref())
                        .await
                    {
                        Ok(()) => {
                            dispatch(state, msg.source, &peer, req)
                                .instrument(span)
                                .await
                        }
                        Err(response) => *response,
                    };
                #[cfg(test)]
                if let Response::Ok { data } = &response {
                    assert!(
                        mxr_sdk::ops::reply_matches(req, data),
                        "the Rust SDK does not accept this reply to {request}: {data:?}"
                    );
                }
                let presence_only = matches!(
                    req,
                    Request::RemoteAuthority {
                        request: mxr_protocol::RemoteRequest::TouchSession { .. }
                            | mxr_protocol::RemoteRequest::CloseSession { .. }
                    }
                );
                if !request_is_read_only(req)
                    && !presence_only
                    && state.config_snapshot().modes_enabled()
                {
                    state.mode_cache.note_mutation();
                }

                let ok = response_succeeded(&response);
                let activity_request = match req {
                    Request::RemoteRead { request, .. } => request.as_ref(),
                    _ => req,
                };
                let account_id_for_activity =
                    request_account_id(activity_request).map(mxr_core::AccountId::as_str);
                if let Some(mut entry) = crate::activity::mapper::map_request(
                    activity_request,
                    msg.source,
                    account_id_for_activity.as_deref(),
                    ok,
                ) {
                    crate::activity::mapper::attach_outcome(&mut entry, &response);
                    state.activity.record(entry);
                }
                crate::chimes::play_for_request_response(state, msg.source, req, &response);

                response
            }
            _ => Response::error("Expected a Request"),
        };

    IpcMessage {
        expected_workspace: None,
        id: msg.id,
        source: ::mxr_protocol::ClientKind::Daemon,
        payload: IpcPayload::Response(response_data),
    }
}

pub async fn handle_request(state: &Arc<AppState>, msg: &IpcMessage) -> IpcMessage {
    let mut internal = msg.clone();
    if internal.expected_workspace.is_none() {
        if let IpcPayload::Request(request) = &internal.payload {
            if workspace_owner::required(request) {
                if let Ok((workspace_id, recovery_generation)) =
                    state.store.archive_workspace().await
                {
                    internal.expected_workspace = Some(mxr_protocol::ArchiveWorkspaceData {
                        workspace_id,
                        recovery_generation,
                    });
                }
            }
        }
    }
    handle_request_with_peer(state, &internal, PeerInfo::local()).await
}

async fn dispatch(
    state: &Arc<AppState>,
    source: ClientKind,
    peer: &PeerInfo,
    req: &Request,
) -> Response {
    if state.is_restore_pending() && !recovery::allowed_while_paused(req) {
        return Response::error("Restored workspace is paused; inspect mxr recovery status and explicitly activate after stopping the source owner");
    }
    let started_at = std::time::Instant::now();
    let request = request_kind(req);
    let account_id =
        request_account_id(req).map_or_else(|| "-".to_string(), mxr_core::AccountId::as_str);
    let account_key = request_account_key(req).unwrap_or("-");
    tracing::debug!(request, account_id, account_key, peer = ?peer.auth, "handling request");

    let config = state.config_snapshot();
    if let Err(message) = enforce_safety_policy(config.general.safety_policy, req) {
        tracing::warn!(request, account_id, account_key, error = %message, "request rejected by safety policy");
        return Response::error(message);
    }
    if let Err(message) = enforce_client_profile(state, &config, source, req).await {
        tracing::warn!(request, account_id, account_key, source = source.as_str(), error = %message, "request rejected by client profile");
        return Response::error(message);
    }
    if let Err(message) = feature_gate::enforce(&config, req) {
        tracing::warn!(request, account_id, account_key, error = %message, "request rejected because module is disabled");
        return Response::error(message);
    }

    let scoped_profile = account_scope::profile_name(source)
        .and_then(|name| config.agent_surfaces.profiles.get(name));
    let scoped_caller = account_scope::profile_name(source).is_some();
    if let Some(view) = scoped_profile
        .is_none()
        .then(|| mode_cache::ModeView::of(req))
        .flatten()
    {
        let result = Box::pin(state.mode_cache.read(state, view)).await;
        let result = row_seen::decorate(state, result).await;
        return respond(result, request, &account_id, account_key, started_at);
    }
    let result = match req {
        Request::RemoteRead {
            expected_workspace,
            client_id,
            mail_secret,
            request,
        } => {
            remote::read_owned_as(
                state,
                client_id,
                mail_secret,
                request,
                expected_workspace.as_ref(),
                source,
            )
            .await
        }
        Request::PreviewDraft {
            draft,
            context,
            pending_attachments,
        } => draft_preview::preview(state, draft, context, pending_attachments).await,
        Request::GetRemoteReady => Err(HandlerError::RemoteAuthorityDenied(
            "Remote readiness requires authenticated admission".into(),
        )),
        Request::RemoteAuthority { request } => remote::handle(state, peer, request).await,
        Request::GetRecoveryStatus => recovery::status(state).await,
        Request::ActivateRecovery {
            expected_workspace,
            source_owner_stopped,
            dry_run,
        } => recovery::activate(state, expected_workspace, *source_owner_stopped, *dry_run).await,
        Request::PrepareRecoveredDraft {
            draft_id,
            expected_revision,
            expected_workspace,
            dry_run,
        } => {
            recovery::prepare(
                state,
                draft_id,
                *expected_revision,
                expected_workspace,
                *dry_run,
            )
            .await
        }
        Request::ListEnvelopes {
            label_id,
            account_id,
            limit,
            offset,
            label_role,
        } => {
            mailbox::list_envelopes(
                state,
                label_id.as_ref(),
                account_id.as_ref(),
                *limit,
                *offset,
                label_role.as_deref(),
            )
            .await
        }
        Request::ListEnvelopesByIds { message_ids } => {
            mailbox::list_envelopes_by_ids(state, message_ids).await
        }
        Request::GetEnvelope { message_id } => mailbox::get_envelope(state, message_id).await,
        Request::GetBody { message_id } => mailbox::get_body(state, message_id).await,
        Request::GetInvite { message_id } => mailbox::get_invite(state, message_id).await,
        Request::ListInvites { account_id, limit } => {
            mailbox::list_invites(state, account_id.as_ref(), *limit).await
        }
        Request::ListCalendarEvents {
            account_id,
            limit,
            since_utc,
        } => calendar_events::list_events(state, account_id.as_ref(), *limit, *since_utc).await,
        Request::ExportCalendarIcs { message_id } => {
            calendar_events::export_ics(state, message_id).await
        }
        Request::GetCalDavStatus => caldav::status(state).await,
        Request::ListCalDavEvents {
            start_utc,
            end_utc,
            limit,
        } => caldav::list_events(state, *start_utc, *end_utc, *limit).await,
        Request::SetCalDavConnection { connection } => {
            caldav::set_connection(state, connection.as_ref()).await
        }
        Request::PushCalendarEventCalDav {
            message_id,
            dry_run,
            force,
        } => caldav::push_event(state, message_id, *dry_run, *force).await,
        Request::DeleteCalendarEventCalDav {
            message_id,
            dry_run,
            force,
        } => caldav::delete_event(state, message_id, *dry_run, *force).await,
        Request::BackfillCalendarInvites { account_id } => {
            mailbox::backfill_invites(state, account_id.as_ref()).await
        }
        Request::RespondInvite {
            message_id,
            action,
            dry_run,
        } => mailbox::respond_invite(state, message_id, *action, *dry_run).await,
        Request::PrepareInviteResponse { message_id, action } => {
            mailbox::prepare_invite_response(state, message_id, *action).await
        }
        Request::MarkInviteAnswered {
            message_id,
            attendee_email,
            partstat,
        } => mailbox::mark_invite_answered(state, message_id, attendee_email, *partstat).await,
        Request::GetHtmlImageAssets {
            message_id,
            allow_remote,
        } => mailbox::get_html_image_assets(state, message_id, *allow_remote).await,
        Request::ReadInlineImage {
            message_id,
            source,
            offset,
            length,
        } => mailbox::read_inline_image(state, message_id, source, *offset, *length).await,
        Request::DownloadAttachment {
            message_id,
            attachment_id,
            destination,
        } => {
            mailbox::download_attachment(state, message_id, attachment_id, destination.as_deref())
                .await
        }
        Request::PreviewDraftAttachment { metadata } => draft_attachments::preview(metadata),
        Request::BeginDraftAttachment { metadata } => {
            draft_attachments::begin(state, metadata).await
        }
        Request::WriteDraftAttachmentChunk {
            draft_id,
            account_id,
            resource_id,
            offset,
            data_base64,
        } => {
            draft_attachments::write_chunk(
                state,
                draft_id,
                account_id,
                resource_id,
                *offset,
                data_base64,
            )
            .await
        }
        Request::FinalizeDraftAttachment {
            draft_id,
            account_id,
            resource_id,
        } => draft_attachments::finalize(state, draft_id, account_id, resource_id).await,
        Request::GetAttachmentTransferMetadata {
            message_id,
            attachment_id,
        } => mailbox::attachment_transfer_metadata(state, message_id, attachment_id).await,
        Request::ReadAttachmentChunk {
            message_id,
            attachment_id,
            offset,
            length,
        } => {
            mailbox::read_attachment_chunk(state, message_id, attachment_id, *offset, *length).await
        }
        Request::OpenAttachment {
            message_id,
            attachment_id,
        } => mailbox::open_attachment(state, message_id, attachment_id).await,
        Request::ListBodies { message_ids } => mailbox::list_bodies(state, message_ids).await,
        Request::GetThread { thread_id, window } => {
            mailbox::get_thread(state, thread_id, window.as_ref()).await
        }
        Request::ListThreads {
            account_id,
            label_id,
            limit,
            offset,
            sort,
            label_role,
            thread_ids,
            category_id,
            saved_search,
            subscription_sender,
            subscriptions,
        } if thread_ids.is_empty() => {
            if let Some(name) = saved_search.as_deref() {
                diagnostics::list_saved_search_threads(
                    state,
                    name,
                    account_id.as_ref(),
                    *limit,
                    *offset,
                    sort.clone().unwrap_or(mxr_core::types::SortOrder::DateDesc),
                )
                .await
            } else {
                mailbox::list_threads(
                    state,
                    account_id.as_ref(),
                    label_id.as_ref(),
                    *limit,
                    *offset,
                    sort.clone(),
                    label_role.as_deref(),
                    category_id.as_ref(),
                    subscription_sender.as_deref(),
                    *subscriptions,
                )
                .await
            }
        }
        Request::ListThreads {
            account_id,
            thread_ids,
            ..
        } => mailbox::list_named_threads(state, account_id.as_ref(), thread_ids).await,
        Request::ListLabels {
            account_id,
            all_accounts,
        } => mailbox::list_labels(state, account_id.as_ref(), *all_accounts).await,
        Request::SystemMailboxCounts { account_id } => {
            mailbox::system_mailbox_counts(state, account_id.as_ref()).await
        }
        Request::CreateLabel {
            name,
            color,
            account_id,
        } => mailbox::create_label(state, name, color.as_deref(), account_id.as_ref()).await,
        Request::DeleteLabel { name, account_id } => {
            mailbox::delete_label(state, name, account_id.as_ref()).await
        }
        Request::RenameLabel {
            old,
            new,
            account_id,
        } => mailbox::rename_label(state, old, new, account_id.as_ref()).await,
        Request::ListCategories { account_id } => categories::list(state, account_id.as_ref())
            .await
            .map_err(Into::into),
        Request::ListCategoryMessages {
            category_id,
            account_id,
            limit,
            offset,
        } => categories::list_messages(state, category_id, account_id.as_ref(), *limit, *offset)
            .await
            .map_err(Into::into),
        Request::GetCategoryMemberships {
            account_id,
            message_ids,
            category_ids,
        } => {
            categories::membership_states(state, account_id.as_ref(), message_ids, category_ids)
                .await
        }
        Request::CreateCategory { name } => {
            categories::create(state, name).await.map_err(Into::into)
        }
        Request::PreviewCategoryName { category_id, name } => {
            categories::preview_name(state, category_id.as_ref(), name)
                .await
                .map_err(Into::into)
        }
        Request::RenameCategory {
            category_id,
            new_name,
        } => categories::rename(state, category_id, new_name)
            .await
            .map_err(Into::into),
        Request::PreviewCategoryMembership {
            account_id,
            message_ids,
            add_category_ids,
            remove_category_ids,
        } => {
            Box::pin(categories::preview_membership(
                state,
                account_id.as_ref(),
                message_ids,
                add_category_ids,
                remove_category_ids,
            ))
            .await
        }
        Request::ApplyCategoryMembership { preview_token } => {
            Box::pin(categories::apply_membership(state, preview_token))
                .await
                .map_err(Into::into)
        }
        Request::PreviewDeleteCategory { category_id } => {
            categories::preview_delete(state, category_id)
                .await
                .map_err(Into::into)
        }
        Request::DeleteCategory { preview_token } => categories::delete(state, preview_token)
            .await
            .map_err(Into::into),
        Request::UndoCategoryMembership { mutation_id } => {
            categories::undo_membership(state, mutation_id)
                .await
                .map_err(Into::into)
        }
        Request::ListAccounts => accounts::list_accounts(state).await,
        Request::ListAccountsConfig => accounts::list_accounts_config(),
        Request::AuthorizeAccountConfig {
            account,
            reauthorize,
        } => accounts::authorize_account(account.clone(), *reauthorize).await,
        Request::StartAuthSession {
            account,
            reauthorize,
            flow,
            redirect_port,
        } => {
            auth_sessions::start_auth_session(
                state,
                account.clone(),
                *reauthorize,
                *flow,
                *redirect_port,
            )
            .await
        }
        Request::GetAuthSession { session_id } => {
            auth_sessions::get_auth_session(state, session_id)
        }
        Request::CancelAuthSession { session_id } => {
            auth_sessions::cancel_auth_session(state, session_id)
        }
        Request::CompleteAuthSession {
            session_id,
            save_account,
            authorization,
        } => {
            auth_sessions::complete_auth_session(
                state,
                session_id,
                *save_account,
                authorization.as_ref(),
            )
            .await
        }
        Request::UpsertAccountConfig { account } => {
            accounts::upsert_account(state, account.clone(), !scoped_caller).await
        }
        Request::SetAccountIdentity {
            key,
            color,
            tag,
            dry_run,
        } => Ok(ResponseData::AccountOperation {
            result: account_config::set_account_identity(
                state,
                key,
                *color,
                tag.as_deref(),
                *dry_run,
                !scoped_caller,
            )
            .await,
        }),
        Request::SetDefaultAccount { key } => accounts::set_default_account_key(state, key).await,
        Request::TestAccountConfig { account } => {
            accounts::test_account(state, account.clone()).await
        }
        Request::DiscoverAccountSettings { email } => accounts::discover_settings(email).await,
        Request::ListCompanionApps => Ok(state.companion_apps.list()),
        Request::InstallCompanionApp { app } => state.companion_apps.install(*app),
        Request::DisableAccountConfig { key } => accounts::disable_account(state, key).await,
        Request::RemoveAccountConfig {
            key,
            purge_local_data,
            dry_run,
        } => accounts::remove_account(state, key, *purge_local_data, *dry_run).await,
        Request::RepairAccountConfig { account } => {
            accounts::repair_account(state, account.clone()).await
        }
        Request::RuleTreatment {
            form,
            preview_token,
        } => Box::pin(rule_treatment::run(state, form, preview_token.as_deref())).await,
        Request::RuleCategories {
            form,
            preview_token,
            delete,
        } => {
            Box::pin(category_rules::run(
                state,
                form,
                preview_token.as_deref(),
                *delete,
            ))
            .await
        }
        Request::ExplainCategoryMembership {
            message_id,
            category_id,
        } => category_rules::explain(state, message_id, category_id).await,
        Request::ListRules => rules::list_rules(state).await,
        Request::GetRule { rule } => rules::get_rule(state, rule).await,
        Request::GetRuleForm { rule } => rules::get_rule_form(state, rule).await,
        Request::UpsertRule { rule } => rules::upsert_rule_value(state, rule.clone()).await,
        Request::DeleteRule { rule } => rules::delete_rule(state, rule).await,
        Request::UpsertRuleForm {
            account_id,
            existing_rule,
            name,
            condition,
            action,
            priority,
            enabled,
        } => {
            rules::upsert_rule_form(
                state,
                &mxr_protocol::RuleFormData {
                    id: existing_rule.clone(),
                    account_id: account_id.clone(),
                    name: name.clone(),
                    condition: condition.clone(),
                    action: action.clone(),
                    priority: *priority,
                    enabled: *enabled,
                },
            )
            .await
        }
        Request::ListRuleHistory { rule, limit } => {
            rules::list_rule_history(state, rule.as_ref(), *limit).await
        }
        Request::DryRunRules { rule, all, after } => {
            rules::dry_run(state, rule.as_ref(), *all, after.as_ref()).await
        }
        Request::ListSavedSearches => platform::list_saved_searches(state).await,
        Request::ListSavedSearchUnreadCounts => {
            platform::list_saved_search_unread_counts(state).await
        }
        Request::ListSubscriptions {
            account_id,
            limit,
            all_accounts,
        } => platform::list_subscriptions(state, account_id.as_ref(), *limit, *all_accounts).await,
        Request::ListStorageBreakdown {
            account_id,
            group_by,
            limit,
        } => platform::list_storage_breakdown(state, account_id.as_ref(), *group_by, *limit).await,
        Request::ListLargestMessages {
            account_id,
            since_days,
            limit,
        } => platform::list_largest_messages(state, account_id.as_ref(), *since_days, *limit).await,
        Request::Wrapped {
            account_id,
            since_unix,
            until_unix,
            label,
        } => platform::wrapped(state, account_id.as_ref(), *since_unix, *until_unix, label).await,
        Request::ListStaleThreads {
            account_id,
            perspective,
            older_than_days,
            within_days,
            limit,
        } => {
            platform::list_stale_threads(
                state,
                account_id.as_ref(),
                *perspective,
                *older_than_days,
                *within_days,
                *limit,
            )
            .await
        }
        Request::ListContactAsymmetry {
            account_id,
            min_inbound,
            limit,
        } => {
            platform::list_contact_asymmetry(state, account_id.as_ref(), *min_inbound, *limit).await
        }
        Request::ListContactDecay {
            account_id,
            threshold_days,
            max_lookback_days,
            limit,
        } => {
            platform::list_contact_decay(
                state,
                account_id.as_ref(),
                *threshold_days,
                *max_lookback_days,
                *limit,
            )
            .await
        }
        Request::RefreshContacts => platform::refresh_contacts(state).await,
        Request::RebuildAnalytics => platform::rebuild_analytics(state).await,
        Request::RecomputeLinkCounts => platform::recompute_link_counts(state).await,
        Request::CompactStore { dry_run } => store_compaction::compact_store(state, *dry_run).await,
        Request::ListResponseTime {
            account_id,
            direction,
            counterparty,
            since_days,
        } => {
            platform::list_response_time(
                state,
                account_id.as_ref(),
                *direction,
                counterparty.as_deref(),
                *since_days,
            )
            .await
        }
        Request::ListAccountAddresses { account_id } => {
            platform::list_account_addresses(state, account_id).await
        }
        Request::AddAccountAddress {
            account_id,
            email,
            primary,
            dry_run,
        } => platform::add_account_address(state, account_id, email, *primary, *dry_run).await,
        Request::RemoveAccountAddress {
            account_id,
            email,
            dry_run,
        } => platform::remove_account_address(state, account_id, email, *dry_run).await,
        Request::SetPrimaryAccountAddress { account_id, email } => {
            platform::set_primary_account_address(state, account_id, email).await
        }
        Request::GetLlmStatus => platform::llm_status(state).await,
        Request::GetLlmConfig => platform::llm_config(state).await,
        Request::UpdateLlmConfig { config } => {
            platform::update_llm_config(state, config.as_ref().clone()).await
        }
        Request::ReloadLlmConfig => platform::reload_llm_config(state).await,
        Request::SetLlmKey {
            provider,
            key,
            dry_run,
        } => platform::set_llm_key(state, *provider, key, *dry_run).await,
        Request::RemoveLlmKey { provider, dry_run } => {
            platform::remove_llm_key(state, *provider, *dry_run).await
        }
        Request::GetNotificationChimes => notifications::get_notification_chimes(state).await,
        Request::ResolveTime {
            input,
            now,
            time_zone,
        } => time::resolve(state, input, *now, time_zone.as_deref()),
        Request::UpdateNotificationChimes { config } => {
            notifications::update_notification_chimes(state, config.as_ref().clone()).await
        }
        Request::PatchNotificationChimes { patch } => {
            notifications::patch_notification_chimes(state, patch.as_ref().clone()).await
        }
        Request::PreviewNotificationChime { event } => {
            notifications::preview_notification_chime(state, *event).await
        }
        Request::GetSemanticStatus => platform::semantic_status(state).await,
        Request::EnableSemantic { enabled } => platform::enable_semantic(state, *enabled).await,
        Request::InstallSemanticProfile { profile } => {
            platform::install_semantic_profile(state, *profile).await
        }
        Request::UseSemanticProfile { profile } => {
            platform::use_semantic_profile(state, *profile).await
        }
        Request::ReindexSemantic { force } => platform::reindex_semantic(state, *force).await,
        Request::BackfillSemantic => platform::backfill_semantic(state).await,
        Request::CreateSavedSearch {
            name,
            query,
            account_id,
            search_mode,
        } => {
            platform::create_saved_search(state, name, query, account_id.clone(), *search_mode)
                .await
        }
        Request::DeleteSavedSearch { name } => platform::delete_saved_search(state, name).await,
        Request::UpdateSavedSearch {
            name,
            new_name,
            query,
            search_mode,
            sort,
            icon,
            position,
        } => {
            platform::update_saved_search(
                state,
                name,
                mxr_store::SavedSearchUpdate {
                    new_name: new_name.as_deref(),
                    query: query.as_deref(),
                    search_mode: search_mode.as_ref(),
                    sort: sort.as_ref(),
                    icon: icon.as_deref(),
                    position: *position,
                },
            )
            .await
        }
        Request::RunSavedSearch {
            name,
            limit,
            offset,
            account_id,
        } => platform::run_saved_search(state, name, *limit, *offset, account_id.as_ref()).await,

        Request::ListEvents {
            limit,
            level,
            category,
            since,
            until,
            search,
            category_prefix,
            offset,
        } => {
            admin::list_events(
                state,
                mxr_store::EventLogFilter {
                    limit: *limit,
                    offset: *offset,
                    level: level.as_deref(),
                    category: category.as_deref(),
                    category_prefix: category_prefix.as_deref(),
                    since: *since,
                    until: *until,
                    search: search.as_deref(),
                },
            )
            .await
        }
        Request::GetLogs {
            limit,
            level,
            search,
        } => admin::get_logs(state, *limit, level.as_deref(), search.as_deref()).await,
        Request::ListEventCategories => admin::list_event_categories(state).await,
        Request::CountEvents {
            level,
            category,
            category_prefix,
            since,
            until,
            search,
        } => {
            admin::count_events(
                state,
                mxr_store::EventLogFilter {
                    level: level.as_deref(),
                    category: category.as_deref(),
                    category_prefix: category_prefix.as_deref(),
                    since: *since,
                    until: *until,
                    search: search.as_deref(),
                    ..mxr_store::EventLogFilter::default()
                },
            )
            .await
        }
        Request::GetDoctorReport => admin::doctor_report(state).await,
        Request::GenerateBugReport {
            verbose,
            full_logs,
            since,
        } => admin::bug_report(*verbose, *full_logs, since.clone()).await,
        Request::GetStatus => admin::get_status(state).await,
        Request::GetDaemonIdentity => Ok(admin::daemon_identity()),
        Request::GetEventChanges { since, limit } => Ok(state.event_changes.changes(
            state.remote_lifecycle.boot_id(),
            since.as_deref(),
            *limit,
        )),
        Request::Ping => Ok(ResponseData::Pong),
        Request::Shutdown => admin::shutdown(state).await,
        Request::DeclareClient { .. } => Err(HandlerError::InvalidRequest(
            "client declaration is only accepted during connection setup".into(),
        )),
        Request::RestrictToLocalReads => Err(HandlerError::InvalidRequest(
            "a local-read limit is only accepted on a client connection".into(),
        )),
        Request::Authenticate { .. } => Ok(ResponseData::Authenticated),

        Request::ListActivity {
            filter,
            limit,
            cursor,
        } => activity::list_activity(state, filter, *limit, *cursor).await,
        Request::CountActivity { filter } => activity::count_activity(state, filter).await,
        Request::ActivityStats {
            since,
            until,
            group_by,
        } => activity::activity_stats(state, *since, *until, *group_by).await,
        Request::ExportActivity {
            filter,
            format,
            path,
        } => activity::export_activity(state, filter, *format, path.clone()).await,
        Request::RedactActivity {
            ids,
            filter,
            dry_run,
        } => activity::redact_activity(state, ids, filter.as_ref(), *dry_run).await,
        Request::PruneActivity {
            before_ts,
            tier,
            dry_run,
        } => activity::prune_activity(state, *before_ts, *tier, *dry_run).await,
        Request::PauseActivity { until_ts } => activity::pause_activity(state, *until_ts).await,
        Request::ResumeActivity => activity::resume_activity(state).await,
        Request::ListSavedActivityFilters => activity::list_saved_filters(state).await,
        Request::GetSavedActivityFilter { slug } => activity::get_saved_filter(state, slug).await,
        Request::UpsertSavedActivityFilter { slug, name, filter } => {
            activity::upsert_saved_filter(state, slug, name, filter).await
        }
        Request::DeleteSavedActivityFilter { slug } => {
            activity::delete_saved_filter(state, slug).await
        }

        Request::Search {
            query,
            limit,
            offset,
            account_id,
            mode,
            sort,
            explain,
            limit_from_config,
        } => {
            let search_config = state.config_snapshot().search;
            let limit = if *limit_from_config {
                search_page_size_from_config(search_config.max_results)
            } else {
                *limit
            };
            runtime::search(
                state,
                query,
                limit,
                *offset,
                account_id.as_ref(),
                mode.unwrap_or(search_config.default_mode),
                sort.clone()
                    .unwrap_or_else(|| search_config.default_sort.into()),
                *explain,
            )
            .await
        }
        Request::Count {
            query,
            account_id,
            mode,
        } => {
            runtime::count(
                state,
                query,
                account_id.as_ref(),
                mode.unwrap_or(state.config_snapshot().search.default_mode),
            )
            .await
        }
        Request::SearchAggregation {
            query,
            account_id,
            mode,
            group_by,
            limit,
        } => {
            runtime::search_aggregation(
                state,
                query,
                account_id.as_ref(),
                mode.unwrap_or(state.config_snapshot().search.default_mode),
                *group_by,
                *limit,
            )
            .await
        }
        Request::GetHeaders { message_id } => runtime::get_headers(state, message_id).await,
        Request::SyncNow {
            account_id,
            background,
        } => runtime::sync_now(state, account_id.as_ref(), *background).await,
        Request::PreviewSyncAll => {
            let allowed = match scoped_profile {
                Some(profile) => match account_scope::allowed_accounts(state, profile).await {
                    Ok(accounts) => Some(accounts),
                    Err(error) => return Response::error(error),
                },
                None => None,
            };
            diagnostics_impl::preview_sync_all(state, allowed.as_deref()).await
        }
        Request::SyncAll => {
            let allowed = match scoped_profile {
                Some(profile) => match account_scope::allowed_accounts(state, profile).await {
                    Ok(accounts) => Some(accounts),
                    Err(error) => return Response::error(error),
                },
                None => None,
            };
            diagnostics_impl::sync_all(state, allowed.as_deref()).await
        }
        Request::ExportThread { thread_id, format } => {
            runtime::export_thread(state, thread_id, format).await
        }
        Request::ExportSearch {
            query,
            account_id,
            format,
        } => runtime::export_search(state, query, account_id.as_ref(), format).await,
        Request::Mutation {
            mutation: cmd,
            client_correlation_id,
        } => mutations::mutation(state, cmd, client_correlation_id.as_deref()).await,
        Request::StartMutationJob {
            mutation: cmd,
            client_correlation_id,
        } => {
            mutations::start_mutation_job(
                state.clone(),
                cmd.clone(),
                client_correlation_id.clone(),
                mutations::ChunkGuard::None,
            )
            .await
        }
        Request::PreviewSelection {
            selection,
            mutation,
            sample_size,
        } => selection_jobs::preview_selection(state, selection, mutation, *sample_size).await,
        Request::StartSelectionJob {
            job_id,
            preview_token,
            selection,
            mutation,
            client_correlation_id,
        } => {
            selection_jobs::start_selection_job(
                state,
                source,
                job_id,
                preview_token,
                selection,
                mutation,
                client_correlation_id.as_deref(),
            )
            .await
        }
        Request::GetArchiveWorkspace => archive_recovery::workspace(state).await,
        Request::PreviewArchive { identity, mutation } => {
            archive_recovery::preview(state, identity, mutation)
                .await
                .map_err(|error| archive_recovery::with_identity_error(identity, error))
        }
        Request::SubmitArchive {
            identity,
            review_id,
            mutation,
        } => archive_recovery::submit(state.clone(), source, identity, review_id, mutation)
            .await
            .map_err(|error| archive_recovery::with_identity_error(identity, error)),
        Request::GetArchiveOperation { identity } => archive_recovery::get(state, identity)
            .await
            .map_err(|error| archive_recovery::with_identity_error(identity, error)),
        Request::ListJobs => mutations::list_jobs(state).await,
        Request::GetJob { job_id } => mutations::get_job(state, job_id).await,
        Request::UndoMutation { mutation_id } => {
            match archive_recovery::stop_for_undo(state, mutation_id).await {
                Ok(archive_recovery::StopForUndo::Stopped {
                    has_undo_items: false,
                }) => Ok(ResponseData::Ack),
                Ok(_) => mutations::undo_mutation(state, mutation_id).await,
                Err(error) => Err(error),
            }
        }
        Request::UndoPreview { mutation_id } => mutations::undo_preview(state, mutation_id).await,
        Request::Snooze {
            message_id,
            wake_at,
        } => mutations::snooze(state, message_id, wake_at).await,
        Request::Unsnooze { message_id } => mutations::unsnooze(state, message_id).await,
        Request::ListSnoozed => mutations::list_snoozed(state).await,
        Request::SetReplyLater { message_id, flag } => {
            reply_later::set_reply_later(state, message_id, *flag).await
        }
        Request::ListReplyQueue => reply_later::list_reply_queue(state).await,
        Request::SetAutoReminder {
            sent_message_id,
            remind_at,
        } => reply_later::set_auto_reminder(state, sent_message_id, *remind_at).await,
        Request::CancelAutoReminder { sent_message_id } => {
            reply_later::cancel_auto_reminder(state, sent_message_id).await
        }
        Request::ScheduleSend {
            managed_attachments_reviewed,
            draft_id,
            send_at,
            expected_revision,
            undo_window,
        } => {
            async {
                if !managed_attachments_reviewed {
                    draft_attachments::require_review_flag(state, draft_id).await?;
                }
                mutations::schedule_send(
                    state,
                    draft_id,
                    *send_at,
                    *expected_revision,
                    *undo_window,
                )
                .await
            }
            .await
        }
        Request::CancelScheduledSend { draft_id, .. } => {
            mutations::cancel_scheduled_send(state, draft_id).await
        }
        Request::ListScheduledSends { account_id } => {
            mutations::list_scheduled_sends(state, account_id.as_ref()).await
        }
        Request::ListSnippets => snippets::list_snippets(state).await,
        Request::SetSnippet { name, body, vars } => {
            snippets::set_snippet(state, name.clone(), body.clone(), vars.clone()).await
        }
        Request::DeleteSnippet { name } => snippets::delete_snippet(state, name).await,
        Request::ListDeliveries { account_id, filter } => {
            deliveries::list_deliveries(state, account_id.as_ref(), filter.as_deref()).await
        }
        Request::GetDelivery { delivery_id } => deliveries::get_delivery(state, delivery_id).await,
        Request::ResolveDelivery { delivery_id } => {
            deliveries::resolve_delivery(state, delivery_id).await
        }
        Request::DismissDelivery { delivery_id } => {
            deliveries::dismiss_delivery(state, delivery_id).await
        }
        Request::ReopenDelivery { delivery_id } => {
            deliveries::reopen_delivery(state, delivery_id).await
        }
        Request::ScanDeliveries {
            account_id,
            since_days,
            dry_run,
        } => deliveries::scan_deliveries(state, account_id.as_ref(), *since_days, *dry_run).await,
        Request::ListSignatures => signatures::list_signatures(state).await,
        Request::ListSignatureDefaults => signatures::list_signature_defaults(state).await,
        Request::SetSignature { name, body } => {
            signatures::set_signature(state, name.clone(), body.clone()).await
        }
        Request::DeleteSignature { name } => signatures::delete_signature(state, name).await,
        Request::SetSignatureDefault {
            name,
            kind,
            account_id,
            from_email,
        } => {
            signatures::set_signature_default(
                state,
                name,
                *kind,
                account_id.as_ref(),
                from_email.as_deref(),
            )
            .await
        }
        Request::ClearSignatureDefault {
            kind,
            account_id,
            from_email,
        } => {
            signatures::clear_signature_default(
                state,
                *kind,
                account_id.as_ref(),
                from_email.as_deref(),
            )
            .await
        }
        Request::ResolveSignature {
            name,
            kind,
            account_id,
            from_email,
        } => {
            signatures::resolve_signature(
                state,
                name.as_deref(),
                *kind,
                account_id.as_ref(),
                from_email.as_deref(),
            )
            .await
        }
        Request::GetSenderProfile { account_id, email } => {
            sender_view::get_sender_profile(state, account_id, email).await
        }
        Request::ListSenders {
            account_id,
            limit,
            since_unix,
        } => platform::list_senders(state, account_id.as_ref(), *limit, *since_unix).await,
        Request::GetRelationshipProfile { account_id, email } => {
            relationship_profile::get_relationship_profile(state, account_id, email).await
        }
        Request::RebuildRelationshipProfile { account_id, email } => {
            relationship_profile::rebuild_relationship_profile(state, account_id, email).await
        }
        Request::RebuildRelationshipProfiles {
            account_id,
            since_days,
            dry_run,
        } => {
            relationship_profile::rebuild_relationship_profiles(
                state,
                account_id.as_ref(),
                *since_days,
                *dry_run,
            )
            .await
        }
        Request::ListCommitments {
            account_id,
            email,
            status,
        } => commitments::list_commitments(state, account_id, email.as_deref(), *status).await,
        Request::ResolveCommitment { commitment_id } => {
            commitments::resolve_commitment(state, commitment_id).await
        }
        Request::ReopenCommitment { commitment_id } => {
            commitments::reopen_commitment(state, commitment_id).await
        }
        Request::ListOwedReplies {
            account_id,
            older_than_days,
            within_days,
            limit,
            all,
        } => {
            owed::list_owed_replies(
                state,
                account_id,
                owed::OwedQuery {
                    older_than_days: *older_than_days,
                    within_days: *within_days,
                    limit: *limit,
                    all: *all,
                },
            )
            .await
        }
        Request::GetDesk {
            account_id,
            lane_limit,
        } => desk::get_desk(state, account_id.as_ref(), *lane_limit).await,
        Request::DismissDeskThreads {
            thread_ids,
            dry_run,
        } => desk::dismiss_threads(state, thread_ids, *dry_run).await,
        Request::RestoreDeskThreads { thread_ids } => {
            desk::restore_threads(state, thread_ids).await
        }
        Request::ResolveDeskItems { items, dry_run } => {
            desk_done::resolve_desk_items(state, items, *dry_run).await
        }
        Request::DeferThreads {
            thread_ids,
            until,
            dry_run,
        } => deferral::defer_threads(state, thread_ids, *until, *dry_run).await,
        Request::ListPlace {
            place,
            account_id,
            sender_email,
            limit,
            offset,
            messages_per_bundle,
            message_offset,
        } => {
            places::list_place(
                state,
                *place,
                account_id.as_ref(),
                sender_email.as_deref(),
                places::PlacePage {
                    limit: *limit,
                    offset: *offset,
                    messages_per_bundle: *messages_per_bundle,
                    message_offset: *message_offset,
                },
            )
            .await
        }
        Request::GetMessageKind { message_id } => places::get_message_kind(state, message_id).await,
        Request::SetSenderKind {
            account_id,
            sender_email,
            kind,
        } => arrivals::set_sender_kind(state, account_id, sender_email, *kind).await,
        Request::PinMessages {
            message_ids,
            pinned,
        } => places::pin_messages(state, message_ids, *pinned).await,
        Request::SweepPlace {
            place,
            account_id,
            sender_email,
            dry_run,
            preview_token,
        } => {
            sweep_job::sweep_place(
                state,
                *place,
                account_id.as_ref(),
                sender_email.as_deref(),
                *dry_run,
                preview_token.as_deref(),
            )
            .await
        }
        Request::ArchiveAsk {
            question,
            filters,
            limit,
        } => archive_ask::ask(state, question, filters, *limit as usize).await,
        Request::ListDecisionLog {
            account_id,
            topic,
            since_days,
            limit,
        } => list_decision_log(state, account_id, topic.as_deref(), *since_days, *limit).await,
        Request::RebuildDecisionLog {
            account_id,
            since_days,
        } => rebuild_decision_log(state, account_id, *since_days).await,
        Request::GetDecision { id } => get_decision(state, id).await,
        Request::SendTimeRecommendation {
            account_id,
            recipients,
            proposed_at,
        } => send_time_recommendation(state, account_id, recipients, *proposed_at).await,
        Request::GetThreadBriefing { thread_id, refresh } => {
            briefing::get_thread_briefing(state, thread_id, *refresh).await
        }
        Request::GetThreadContext { thread_id } => {
            thread_context::get_thread_context(state, thread_id).await
        }
        Request::GetThreadPreviews { thread_ids } => {
            thread_previews::get_thread_previews(state, thread_ids).await
        }
        Request::GetThreadGist { thread_id, refresh } => {
            thread_gist::get_thread_gist(state, thread_id, *refresh).await
        }
        Request::GetThreadGists {
            thread_ids,
            generate,
            automated,
        } => thread_gists::get_thread_gists(state, thread_ids, *generate, *automated).await,
        Request::DetectPromises {
            source,
            now,
            time_zone,
        } => promises::detect_promises(state, source, *now, time_zone.as_deref()).await,
        Request::RecordPromise {
            message_id,
            what,
            due_at,
            dry_run,
        } => promises::record_promise(state, message_id, what, *due_at, *dry_run).await,
        Request::GetMicrosoftTodoStatus => Ok(microsoft_todo::status()),
        Request::SendTodoToMicrosoft {
            todo_id,
            account_id,
            dry_run,
            fingerprint,
        } => {
            microsoft_todo::link(
                state,
                todo_id,
                account_id.as_ref(),
                *dry_run,
                fingerprint.as_deref(),
            )
            .await
        }
        Request::SyncMicrosoftTodos {
            todo_id,
            account_id,
            dry_run,
        } => {
            let allowed = match (account_id, scoped_profile) {
                (Some(account_id), _) => Some(vec![account_id.clone()]),
                (None, Some(profile)) => {
                    match account_scope::allowed_accounts(state, profile).await {
                        Ok(accounts) => Some(accounts),
                        Err(error) => return Response::error(error),
                    }
                }
                (None, None) => None,
            };
            microsoft_todo::sync(state, todo_id.as_deref(), allowed.as_deref(), *dry_run).await
        }
        Request::GetTodoRunway {
            account_id,
            mark_seen,
        } => todos::get_runway(state, account_id.as_ref(), *mark_seen).await,
        Request::ListTodos {
            account_id,
            state: todo_state,
            limit,
        } => todos::list_todos(state, account_id.as_ref(), *todo_state, *limit).await,
        Request::GetTodo { todo_id } => todos::get_todo(state, todo_id).await,
        Request::GetTodoPaymentDetails { todo_id } => {
            todo_payment::get_payment_details(state, todo_id).await
        }
        Request::SetTodoState {
            todo_ids,
            action,
            dry_run,
        } => todos::set_state(state, todo_ids, *action, *dry_run).await,
        Request::CorrectTodo {
            todo_id,
            reason,
            time_zone,
            edits,
            dry_run,
        } => {
            todos::correct(
                state,
                todo_id,
                *reason,
                edits,
                time_zone.as_deref(),
                *dry_run,
            )
            .await
        }
        Request::UndoTodoCorrection {
            todo_id,
            correction_id,
            dry_run,
        } => todos::undo_correction(state, todo_id, correction_id, *dry_run).await,
        Request::ResolveTodoSuggestion {
            todo_id,
            suggestion_id,
            action,
            dry_run,
        } => todos::resolve_suggestion(state, todo_id, suggestion_id, *action, *dry_run).await,
        Request::ScheduleTodo {
            todo_id,
            when,
            time_zone,
            dry_run,
        } => {
            todos::schedule(
                state,
                todo_id,
                when.as_deref(),
                time_zone.as_deref(),
                *dry_run,
            )
            .await
        }
        Request::UpdateTodo {
            todo_id,
            edits,
            time_zone,
            dry_run,
        } => todos::update(state, todo_id, edits, time_zone.as_deref(), *dry_run).await,
        Request::CreateTodo {
            message_id,
            title,
            kind,
            due,
            time_zone,
            dry_run,
        } => {
            todos::create(
                state,
                message_id,
                title,
                kind.as_deref(),
                due.as_deref(),
                time_zone.as_deref(),
                *dry_run,
            )
            .await
        }
        Request::GetTodoCatchup { account_id } => {
            todos::get_catchup(state, account_id.as_ref()).await
        }
        Request::SetTodoCatchup {
            account_id,
            decision,
            dry_run,
        } => todos::set_catchup(state, account_id.as_ref(), decision, *dry_run).await,
        Request::ListRecords {
            account_id,
            filter,
            limit,
            offset,
        } => records::list_records(state, account_id.as_ref(), filter, *limit, *offset).await,
        Request::ListRecordSubscriptions { account_id } => {
            record_subscriptions::list(state, account_id.as_ref()).await
        }
        Request::GetRecord { record_id } => records::get_record(state, record_id).await,
        Request::AnswerFromRecords {
            query,
            account_id,
            fallback,
            limit,
            list,
            offset,
            list_limit,
        } => {
            let ask = records::AnswerAsk {
                fallback: *fallback,
                limit: *limit,
                list: *list,
                offset: *offset,
                list_limit: *list_limit,
            };
            records::answer_query(state, query, account_id.as_ref(), ask).await
        }
        Request::SetRecordField {
            record_id,
            edit,
            apply_to_sender,
            dry_run,
        } => records::set_field(state, record_id, edit, *apply_to_sender, *dry_run).await,
        Request::DismissRecord {
            record_ids,
            restore,
            dry_run,
        } => records::dismiss(state, record_ids, *restore, *dry_run).await,
        Request::FileRecord {
            message_id,
            kind,
            dry_run,
        } => records::file(state, message_id, *kind, *dry_run).await,
        Request::SetRecordSender {
            message_id,
            verdict,
            kind,
            dry_run,
        } => records::set_sender(state, message_id, verdict.as_deref(), *kind, *dry_run).await,
        Request::ExportRecords {
            account_id,
            filter,
            attachments_dir,
            dry_run,
        } => {
            records::export_records(
                state,
                account_id.as_ref(),
                filter,
                attachments_dir.as_deref(),
                *dry_run,
            )
            .await
        }
        Request::GetKeymap => keymap::get(),
        Request::UpdateKeys { change, dry_run } => keymap::update(change, *dry_run),
        Request::GetModeGuide { mode } => mode_guide::get(state, mode.as_deref()).await,
        Request::SetHintSeen { hint, seen } => mode_guide::set_seen(state, hint, *seen).await,
        Request::SetModeRowSeen {
            account_id,
            mode,
            row_id,
            revision,
            dry_run,
        } => row_seen::mark(state, account_id, *mode, row_id, revision, *dry_run).await,
        Request::GetNow { account_id } => Box::pin(now::get_now(state, account_id.as_ref())).await,
        Request::GetRail { account_id } => {
            Box::pin(rail::get_rail(state, account_id.as_ref())).await
        }
        Request::GetArrivals { .. }
        | Request::ListArrivals { .. }
        | Request::GetArrivalModes { .. }
        | Request::MoveMessage { .. }
        | Request::UndoMove { .. }
        | Request::ListCorrections { .. } => Box::pin(arrivals::handle(state, req)).await,
        Request::GetFreshness { account_id, limit } => {
            freshness::get_freshness(state, account_id.as_ref(), *limit).await
        }
        Request::ListMessages {
            account_id,
            turn,
            filter,
            limit,
        } => {
            messages::list_messages(
                state,
                account_id.as_ref(),
                filter.with_legacy_turn(*turn),
                *limit,
            )
            .await
        }
        Request::GetPerson {
            account_id,
            person,
            topic,
            conversation,
        } => {
            messages::get_person(
                state,
                account_id.as_ref(),
                person,
                topic.as_ref(),
                *conversation,
            )
            .await
        }
        Request::AckMessage {
            thread_id,
            dry_run,
            expect_text,
            preview_token,
        } => {
            messages_ack::ack(
                state,
                thread_id,
                *dry_run,
                expect_text.as_deref(),
                preview_token.as_deref(),
            )
            .await
        }
        Request::MergePeople {
            account_id,
            into,
            addresses,
            dry_run,
        } => messages::merge(state, account_id, into, addresses, *dry_run).await,
        Request::SplitPerson {
            account_id,
            address,
            dry_run,
        } => messages::split(state, account_id, address, *dry_run).await,
        Request::ListMergeSuggestions { account_id } => {
            messages::merge_suggestions(state, account_id.as_ref()).await
        }
        Request::GetModeMembership {
            message_id,
            thread_id,
            thread_ids,
            limit,
        } => {
            modes::get_membership(
                state,
                message_id.as_ref(),
                thread_id.as_ref(),
                thread_ids,
                *limit,
            )
            .await
        }
        Request::GetReadingEdition { .. }
        | Request::GetReadingItem { .. }
        | Request::SetReadingLater { .. }
        | Request::RecordReadingEngagement { .. }
        | Request::FetchArticle { .. }
        | Request::SaveHighlight { .. }
        | Request::UpdateHighlight { .. }
        | Request::RemoveHighlight { .. }
        | Request::ExportReadingHighlights { .. }
        | Request::SetReadingSource { .. }
        | Request::GetMarginaliaStatus
        | Request::SetMarginaliaConnection { .. }
        | Request::SendReadingToMarginalia { .. }
        | Request::SyncMarginaliaHighlights { .. } => {
            Box::pin(reading::handle(state, scoped_profile, req)).await
        }
        Request::GetAssistantAvailability
        | Request::GetAssistantModels
        | Request::GetComposeModels
        | Request::SetAssistantModel { .. }
        | Request::AssistantSend { .. }
        | Request::AssistantDecide { .. }
        | Request::AssistantCancel { .. }
        | Request::SetAssistantAutoApprove { .. }
        | Request::ListAssistantConversations { .. }
        | Request::GetAssistantConversation { .. }
        | Request::GetAssistantStepRows { .. }
        | Request::DeleteAssistantConversation { .. } => {
            Box::pin(assistant::handle(state, req)).await
        }
        Request::SetModeDone {
            thread_ids,
            mode,
            dry_run,
            todo_ids,
            sender,
        } => {
            Box::pin(mode_done::set_mode_done(
                state,
                mode_done::DoneRequest {
                    thread_ids,
                    mode: *mode,
                    dry_run: *dry_run,
                    todo_ids,
                    sender: sender.as_ref(),
                },
            ))
            .await
        }
        Request::DismissImportance {
            message_ids,
            thread_ids,
        } => {
            async {
                let now = chrono::Utc::now();
                if !message_ids.is_empty() {
                    state
                        .store
                        .dismiss_importance_for_messages(message_ids, now)
                        .await?;
                }
                if !thread_ids.is_empty() {
                    state
                        .store
                        .dismiss_importance_for_threads(thread_ids, now)
                        .await?;
                }
                state.mode_cache.note_mutation();
                crate::chimes::emit_daemon_event(
                    state,
                    DaemonEvent::ModesChanged { account_id: None },
                );
                Ok(ResponseData::Ack)
            }
            .await
        }
        Request::ListOneTimeCodes { account_id, limit } => {
            codes::list(state, account_id.as_ref(), *limit).await
        }
        Request::GetUpdatesDigest {
            account_id,
            cut,
            mark_seen,
            expired,
        } => {
            Box::pin(updates::get_digest(
                state,
                account_id.as_ref(),
                *cut,
                *mark_seen,
                *expired,
            ))
            .await
        }
        Request::LetGoDigest {
            account_id,
            cut,
            source_key,
            line_id,
            selection_token,
            dry_run,
        } => {
            Box::pin(updates::let_go(
                state,
                &updates::LetGo {
                    account_id: account_id.as_ref(),
                    cut: *cut,
                    source_key: source_key.as_deref(),
                    line_id: line_id.as_deref(),
                    selection_token: selection_token.as_deref(),
                    dry_run: *dry_run,
                },
            ))
            .await
        }
        Request::SetUpdateSource {
            account_id,
            source,
            setting,
            dry_run,
        } => updates::set_source(state, account_id.as_ref(), source, *setting, *dry_run).await,
        Request::GetRecipientBriefing {
            account_id,
            email,
            refresh,
        } => briefing::get_recipient_briefing(state, account_id, email, *refresh).await,
        Request::SuggestCollaborators { draft, limit } => {
            suggest_recipients::suggest(state, draft, *limit as usize).await
        }
        Request::FindExpert {
            account_id,
            query,
            include_self,
            limit,
        } => expert::find(state, account_id, query, *include_self, *limit as usize).await,
        Request::ExplainEntity {
            account_id,
            query,
            limit,
        } => whois::explain(state, account_id, query, *limit as usize).await,
        Request::WatchCadence {
            account_id,
            email,
            expected_days,
            note,
            allow_list_sender,
        } => {
            watch_cadence(
                state,
                account_id,
                email,
                *expected_days,
                note.clone(),
                *allow_list_sender,
            )
            .await
        }
        Request::UnwatchCadence { account_id, email } => {
            unwatch_cadence(state, account_id, email).await
        }
        Request::ListCadenceWatch { account_id } => list_cadence_watch(state, account_id).await,
        Request::ListCadenceDrift { account_id } => list_cadence_drift(state, account_id).await,
        Request::GetUserVoice { account_id } => user_voice::get_user_voice(state, account_id).await,
        Request::RebuildUserVoice { account_id } => {
            user_voice::rebuild_user_voice(state, account_id).await
        }
        Request::HumanizerScore { text } => humanizer::score_text(text).await,
        Request::HumanizerRewrite {
            text,
            max_iterations,
        } => humanizer::rewrite_text(state, text, *max_iterations).await,
        Request::ListScreenerQueue {
            account_id,
            limit,
            all_senders,
        } => screener::list_queue(state, account_id, *limit, *all_senders).await,
        Request::ListScreenerDecisions { account_id } => {
            screener::list_decisions(state, account_id).await
        }
        Request::SetScreenerDecision {
            account_id,
            sender_email,
            disposition,
            route_label,
        } => {
            screener::set_decision(
                state,
                account_id,
                sender_email.clone(),
                *disposition,
                route_label.clone(),
            )
            .await
        }
        Request::ClearScreenerDecision {
            account_id,
            sender_email,
        } => screener::clear_decision(state, account_id, sender_email).await,
        Request::SummarizeThread { thread_id } => {
            summarize::summarize_thread(state, thread_id).await
        }
        Request::TriageSearch {
            query,
            limit,
            offset,
            account_id,
            mode,
            sort,
        } => {
            triage::triage_search(
                state,
                query,
                *limit,
                *offset,
                account_id.as_ref(),
                mode.unwrap_or(state.config_snapshot().search.default_mode),
                sort.clone().unwrap_or(mxr_core::types::SortOrder::DateDesc),
            )
            .await
        }
        Request::DraftCompose {
            account_id,
            to,
            instruction,
            source_message_id,
            thread_id,
            register,
            length_hint,
        } => {
            draft_compose::draft_compose(
                state,
                account_id.as_ref(),
                to.clone(),
                instruction,
                source_message_id.clone(),
                thread_id.clone(),
                *register,
                *length_hint,
            )
            .await
        }
        Request::DraftRefine {
            draft_id,
            knobs,
            body,
        } => draft_refine::draft_refine(state, draft_id, knobs.clone(), body.as_deref()).await,
        Request::DraftEval {
            account_id,
            limit,
            rewrite,
        } => draft_eval::draft_eval(state, account_id.as_ref(), *limit, *rewrite).await,
        Request::ComposeAssist {
            draft,
            text,
            selection,
            action,
            instruction,
            adjust,
            model,
            revise,
        } => {
            Box::pin(compose_assist::compose_assist(
                state,
                source,
                compose_assist::AssistRequest {
                    draft,
                    text,
                    selection: *selection,
                    action: *action,
                    instruction: instruction.as_deref(),
                    adjust: *adjust,
                    model: model.as_deref(),
                    revise: revise.as_deref(),
                },
            ))
            .await
        }
        Request::ApplyComposeProposal {
            proposal_id,
            draft_id,
        } => compose_assist::apply(state, proposal_id, draft_id).await,
        Request::DraftEvalQuick => compose_eval::quick(state).await,
        Request::ClassifyReport { account_id, limit } => {
            classifier_report::report(state, account_id.as_ref(), *limit).await
        }
        Request::ClassifyCompare {
            account_id,
            policy_version,
            limit,
        } => classifier_report::compare(state, account_id.as_ref(), policy_version, *limit).await,
        Request::ClassifyEval { account_id, set } => {
            classify_eval::classify_eval(state, account_id.as_ref(), *set).await
        }
        Request::ListDrafts => mutations::list_drafts(state).await,
        Request::ListDraftSyncStatuses { account_id } => {
            draft_sync::list_draft_sync_statuses(state, account_id.as_ref()).await
        }
        Request::GetDraftSyncStatus { draft_id } => {
            draft_sync::get_draft_sync_status(state, draft_id).await
        }
        Request::RetryDraftSync { draft_id } => draft_sync::retry_draft_sync(state, draft_id).await,
        Request::ResolveDraftConflict {
            draft_id,
            resolution,
            expected_revision,
        } => {
            draft_sync::resolve_draft_conflict(state, draft_id, *resolution, *expected_revision)
                .await
        }
        Request::ListOrphanedDrafts => mutations::list_orphaned_drafts(state).await,
        Request::ResetOrphanedDraft { draft_id } => {
            mutations::reset_orphaned_draft(state, draft_id).await
        }
        Request::PrepareReply {
            message_id,
            reply_all,
        } => mutations::prepare_reply(state, message_id, *reply_all).await,
        Request::EnsureReplyDraft {
            message_id,
            reply_all,
            dry_run,
        } => mutations::ensure_reply_draft(state, message_id, *reply_all, *dry_run).await,
        Request::SetReplyDraftAudience {
            draft_id,
            reply_all,
            expected_revision,
            dry_run,
        } => {
            mutations::set_reply_draft_audience(
                state,
                draft_id,
                *reply_all,
                *expected_revision,
                *dry_run,
            )
            .await
        }
        Request::PrepareForward { message_id } => {
            mutations::prepare_forward(state, message_id).await
        }
        Request::SendDraft {
            draft,
            send_identity,
            override_safety_token,
            only_if_held,
        } => {
            mutations::send_draft_reviewed(
                state,
                draft,
                send_identity.as_ref(),
                override_safety_token.as_deref(),
                *only_if_held,
            )
            .await
        }
        Request::SaveDraft { draft } => mutations::save_draft(state, draft).await,
        Request::SendStoredDraft {
            managed_attachments_reviewed,
            draft_id,
            send_identity,
            override_safety_token,
        } => {
            async {
                if !managed_attachments_reviewed {
                    draft_attachments::require_review_flag(state, draft_id).await?;
                }
                mutations::send_stored_draft_reviewed(
                    state,
                    draft_id,
                    send_identity.as_ref(),
                    override_safety_token.as_deref(),
                )
                .await
            }
            .await
        }
        Request::GetSendOutcome {
            account_id,
            operation_id,
        } => mutations::get_send_outcome(state, account_id, operation_id).await,
        Request::RecoverSendOutcome {
            account_id,
            operation_id,
            dry_run,
            expected_evidence_sha256,
        } => {
            send_recovery::recover_legacy(
                state,
                account_id,
                operation_id,
                *dry_run,
                expected_evidence_sha256.as_deref(),
            )
            .await
        }
        Request::CheckDraftSafety { draft, context } => {
            mutations::check_draft_safety_request(state, draft, context).await
        }
        Request::ResolveSendFrom { account_id, from } => {
            mutations::resolve_send_from(state, account_id, from.as_ref()).await
        }
        Request::ExtractDraftCommitments { draft } => {
            commitments_extract::extract_request(state, draft).await
        }
        Request::DeleteDraft {
            draft_id,
            expected_revision,
        } => mutations::delete_draft(state, draft_id, *expected_revision).await,
        Request::GetDraft { draft_id } => mutations::get_draft(state, draft_id).await,
        Request::UpdateDraft { draft } => mutations::update_draft(state, draft).await,
        Request::SaveDraftToServer { draft } => mutations::save_draft_to_server(state, draft).await,
        Request::Unsubscribe { message_id } => {
            mutations::unsubscribe(state, message_id, remote::captured_proof().is_some()).await
        }
        Request::PlanUnsubscribe { message_ids } => {
            unsubscribe_plan::plan_unsubscribe(state, message_ids).await
        }
        Request::UnsubscribePurge {
            address,
            account_id,
            dry_run,
            archive_on_no_method,
            preview_token,
        } => {
            mutations::unsubscribe_purge(
                state,
                address,
                account_id.as_ref(),
                *dry_run,
                *archive_on_no_method,
                true,
                preview_token.as_deref(),
                remote::captured_proof().is_some(),
            )
            .await
        }
        Request::CommitUnsubscribePreview {
            address,
            account_id,
            preview_token,
            archive,
            archive_on_no_method,
        } => {
            Box::pin(mutations::unsubscribe_purge(
                state,
                address,
                account_id.as_ref(),
                false,
                *archive_on_no_method,
                *archive,
                Some(preview_token),
                remote::captured_proof().is_some(),
            ))
            .await
        }
        Request::SetFlags { message_id, flags } => {
            mutations::set_flags(state, message_id, *flags).await
        }
        Request::SetKeywords {
            message_id,
            add,
            remove,
            replace,
        } => mutations::set_keywords(state, message_id, add, remove, *replace).await,
        Request::GetSyncStatus { account_id } => runtime::get_sync_status(state, account_id).await,
    };
    let result = match (result, scoped_profile) {
        (Ok(data), Some(profile)) => account_scope::scope_response(state, profile, data)
            .await
            .map_err(HandlerError::from),
        (result, _) => result,
    };
    let result = row_seen::decorate(state, result).await;
    respond(result, request, &account_id, account_key, started_at)
}

fn respond(
    result: HandlerResult,
    request: &str,
    account_id: &str,
    account_key: &str,
    started_at: std::time::Instant,
) -> Response {
    match result {
        Ok(data) => {
            tracing::debug!(
                request,
                account_id,
                account_key,
                elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
                "request completed"
            );
            Response::Ok { data }
        }
        Err(error) => {
            tracing::warn!(
                request,
                account_id,
                account_key,
                elapsed_ms = started_at.elapsed().as_secs_f64() * 1000.0,
                error = %error,
                "request failed"
            );
            error.into_response()
        }
    }
}

fn enforce_safety_policy(policy: SafetyPolicy, req: &Request) -> Result<(), String> {
    match policy {
        SafetyPolicy::Full => Ok(()),
        SafetyPolicy::ReadOnly if request_is_read_only(req) => Ok(()),
        SafetyPolicy::DraftOnly | SafetyPolicy::Restricted
            if request_is_read_only(req) || request_is_draft_only(req) =>
        {
            Ok(())
        }
        SafetyPolicy::ReadOnly => Err(format!(
            "Request `{}` rejected by read-only safety policy",
            request_kind(req)
        )),
        SafetyPolicy::DraftOnly => Err(format!(
            "Request `{}` rejected by draft-only safety policy",
            request_kind(req)
        )),
        SafetyPolicy::Restricted => Err(format!(
            "Request `{}` rejected by restricted safety policy",
            request_kind(req)
        )),
    }
}

async fn enforce_client_profile(
    state: &Arc<AppState>,
    config: &MxrConfig,
    source: ClientKind,
    req: &Request,
) -> Result<(), String> {
    let profile_name = match source {
        ClientKind::Agent | ClientKind::Mcp => source.as_str(),
        ClientKind::Human
        | ClientKind::Tui
        | ClientKind::Cli
        | ClientKind::Script
        | ClientKind::Web
        | ClientKind::Daemon
        | ClientKind::Assistant => return Ok(()),
    };
    if is_assistant_request(req) {
        return Err(format!(
            "{profile_name} clients can't drive the in-app assistant; call mxr's tools directly"
        ));
    }

    let profile = config
        .agent_surfaces
        .profiles
        .get(profile_name)
        .ok_or_else(|| format!("{profile_name} IPC requests require a configured profile"))?;

    enforce_safety_policy(profile.safety_policy, req).map_err(|_| {
        format!(
            "Request `{}` rejected by {profile_name} profile safety policy",
            request_kind(req)
        )
    })?;

    if request_requires_send_capability(req) && !profile.allow_send {
        return Err(format!(
            "Request `{}` rejected by {profile_name} profile send gate",
            request_kind(req)
        ));
    }

    if request_requires_destructive_capability(req) && !profile.allow_destructive {
        return Err(format!(
            "Request `{}` rejected by {profile_name} profile destructive gate",
            request_kind(req)
        ));
    }

    if !profile.allowed_destructive_actions.is_empty() {
        if let Some(action) = request_destructive_action(req) {
            if !profile.allowed_destructive_actions.contains(&action) {
                return Err(format!(
                    "Request `{}` ({action:?}) rejected by {profile_name} profile destructive-action allowlist",
                    request_kind(req)
                ));
            }
        }
    }

    account_scope::enforce_account_allowlist(state, profile_name, profile, req).await
}

fn request_destructive_action(req: &Request) -> Option<DestructiveAction> {
    if request_is_read_only(req) {
        return None;
    }
    match req {
        Request::Mutation { mutation, .. }
        | Request::StartMutationJob { mutation, .. }
        | Request::StartSelectionJob { mutation, .. }
        | Request::SubmitArchive { mutation, .. } => mutation_destructive_action(mutation),
        Request::DeleteLabel { .. } => Some(DestructiveAction::DeleteLabel),
        Request::RemoveAccountConfig { .. } => Some(DestructiveAction::RemoveAccount),
        Request::Unsubscribe { .. }
        | Request::UnsubscribePurge { .. }
        | Request::CommitUnsubscribePreview { .. } => Some(DestructiveAction::Unsubscribe),
        Request::SweepPlace { dry_run: false, .. } => Some(DestructiveAction::Archive),
        Request::SetModeDone { dry_run: false, .. } => Some(DestructiveAction::Archive),
        Request::LetGoDigest { dry_run: false, .. } => Some(DestructiveAction::Archive),
        Request::RedactActivity { .. } => Some(DestructiveAction::RedactActivity),
        Request::PruneActivity { .. } => Some(DestructiveAction::PruneActivity),
        _ => None,
    }
}

fn mutation_destructive_action(cmd: &MutationCommand) -> Option<DestructiveAction> {
    match cmd {
        MutationCommand::Archive { .. } | MutationCommand::ReadAndArchive { .. } => {
            Some(DestructiveAction::Archive)
        }
        MutationCommand::Route { archive, .. } => Some(if *archive {
            DestructiveAction::Archive
        } else {
            DestructiveAction::Move
        }),
        MutationCommand::Trash { .. } => Some(DestructiveAction::Trash),
        MutationCommand::Spam { .. } => Some(DestructiveAction::Spam),
        MutationCommand::Move { .. } => Some(DestructiveAction::Move),
        MutationCommand::Star { .. }
        | MutationCommand::SetRead { .. }
        | MutationCommand::ModifyLabels { .. } => None,
    }
}

fn response_succeeded(response: &Response) -> bool {
    match response {
        Response::Ok {
            data: ResponseData::AccountOperation { result },
        } => result.ok || result.saved,
        Response::Ok {
            data: ResponseData::UnsubscribePurgeResult { result },
        } => !matches!(
            result.status,
            mxr_protocol::UnsubscribePurgeStatusData::Preview
                | mxr_protocol::UnsubscribePurgeStatusData::NoMethod
                | mxr_protocol::UnsubscribePurgeStatusData::Failed
        ),
        Response::Ok { .. } => true,
        _ => false,
    }
}

fn build_reply_references(envelope: &mxr_core::types::Envelope) -> Vec<String> {
    let mut references = envelope.references.clone();
    if let Some(message_id) = &envelope.message_id_header {
        if !references.iter().any(|reference| reference == message_id) {
            references.push(message_id.clone());
        }
    }
    references
}

async fn find_label_by_name(
    state: &AppState,
    account_id: &mxr_core::AccountId,
    name: &str,
) -> Result<mxr_core::Label, String> {
    let labels = state
        .store
        .list_labels_by_account(account_id)
        .await
        .map_err(|e| e.to_string())?;
    labels
        .into_iter()
        .find(|label| label.name == name)
        .ok_or_else(|| format!("Label not found: {name}"))
}

pub(crate) fn html_jobs() -> Vec<&'static dyn mxr_html_worker::AnyJob> {
    vec![&forward::CID_REFERENCES, &mailbox::IMAGE_SOURCES]
}

async fn populate_envelope_label_provider_ids(
    state: &AppState,
    envelope: &mut mxr_core::types::Envelope,
    labels: &[mxr_core::types::Label],
) -> Result<(), String> {
    let label_ids = state
        .store
        .get_message_label_ids(&envelope.id)
        .await
        .map_err(|e| e.to_string())?;
    envelope.label_provider_ids = labels
        .iter()
        .filter(|label| label_ids.iter().any(|id| id == &label.id))
        .map(|label| label.provider_id.clone())
        .collect();
    Ok(())
}

async fn persist_local_label_changes(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    add: &[String],
    remove: &[String],
) -> Result<bool, sqlx::Error> {
    let (account_id, all_matched) =
        persist_local_label_changes_deferred(state, message_id, add, remove).await?;
    state.store.recalculate_label_counts(&account_id).await?;
    Ok(all_matched)
}

async fn persist_local_label_changes_deferred(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    add: &[String],
    remove: &[String],
) -> Result<(mxr_core::AccountId, bool), sqlx::Error> {
    persist_label_changes_matching(state, message_id, add, remove, LabelRefs::IdsOrNames).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LabelRefs {
    IdsOrNames,
    ProviderIds,
}

pub(crate) fn role_for_system_ref(reference: &str) -> Option<mxr_core::types::Role> {
    match reference.to_ascii_uppercase().as_str() {
        "INBOX" => Some(mxr_core::types::Role::Inbox),
        "TRASH" => Some(mxr_core::types::Role::Trash),
        "SPAM" => Some(mxr_core::types::Role::Spam),
        "SENT" => Some(mxr_core::types::Role::Sent),
        "ARCHIVE" => Some(mxr_core::types::Role::Archive),
        "DRAFTS" => Some(mxr_core::types::Role::Drafts),
        _ => None,
    }
}

impl LabelRefs {
    fn find<'a>(
        self,
        labels: &'a [mxr_core::types::Label],
        reference: &str,
    ) -> Option<&'a mxr_core::types::Label> {
        labels
            .iter()
            .find(|label| match self {
                Self::IdsOrNames => label.provider_id == reference || label.name == reference,
                Self::ProviderIds => label.provider_id == reference,
            })
            .or_else(|| match self {
                Self::IdsOrNames => labels
                    .iter()
                    .find(|label| {
                        label.role.is_some()
                            && (label.provider_id.eq_ignore_ascii_case(reference)
                                || label.name.eq_ignore_ascii_case(reference))
                    })
                    .or_else(|| {
                        let expected_role = role_for_system_ref(reference)?;
                        labels
                            .iter()
                            .find(|label| label.role == Some(expected_role))
                    }),
                Self::ProviderIds => None,
            })
    }
}

/// The id an account's mail server uses for its Inbox: `INBOX` on Gmail and
/// IMAP, and any string on JMAP.
pub(crate) fn inbox_provider_id(labels: &[mxr_core::types::Label]) -> String {
    LabelRefs::IdsOrNames
        .find(labels, "INBOX")
        .map_or_else(|| "INBOX".to_string(), |label| label.provider_id.clone())
}

/// The Archive mailbox of a server that keeps archived mail in one, for a
/// message that `prior` says was already there.
///
/// A message that only comes back to the Inbox leaves Archive on JMAP. Undo
/// names Archive as well when the message was in both, and so keeps it there.
pub(crate) fn archive_held_before<'a>(
    labels: &'a [mxr_core::types::Label],
    prior: &[String],
) -> Option<&'a mxr_core::types::Label> {
    labels
        .iter()
        .find(|label| label.role == Some(mxr_core::types::Role::Archive))
        .filter(|label| prior.contains(&label.provider_id))
}

fn is_flag_only_label_ref(reference: &str) -> bool {
    matches!(
        reference.to_ascii_uppercase().as_str(),
        "READ" | "SEEN" | "UNREAD" | "ANSWERED"
    )
}

fn system_flag_effects(add: &[String], remove: &[String]) -> (Option<bool>, Option<bool>) {
    let mut read = None;
    let mut starred = None;
    for (references, wanted) in [(remove, false), (add, true)] {
        for reference in references {
            match reference.to_ascii_uppercase().as_str() {
                "READ" | "SEEN" => read = Some(wanted),
                "UNREAD" => read = Some(!wanted),
                "STARRED" | "FLAGGED" => starred = Some(wanted),
                _ => {}
            }
        }
    }
    (read, starred)
}

async fn apply_local_system_flag_effects(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    add: &[String],
    remove: &[String],
) -> Result<(), sqlx::Error> {
    let (read, starred) = system_flag_effects(add, remove);
    if let Some(read) = read {
        state
            .store
            .set_read(message_id, read, mxr_core::EventSource::User)
            .await?;
    }
    if let Some(starred) = starred {
        state
            .store
            .set_starred(message_id, starred, mxr_core::EventSource::User)
            .await?;
    }
    Ok(())
}

async fn persist_label_changes_matching(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    add: &[String],
    remove: &[String],
    refs: LabelRefs,
) -> Result<(mxr_core::AccountId, bool), sqlx::Error> {
    let envelope = state
        .store
        .get_envelope(message_id)
        .await?
        .ok_or(sqlx::Error::RowNotFound)?;
    let labels = state
        .store
        .list_labels_by_account(&envelope.account_id)
        .await?;
    let mut label_ids = state.store.get_message_label_ids(message_id).await?;
    let mut all_matched = true;

    for label_ref in remove {
        if let Some(label) = refs.find(&labels, label_ref) {
            label_ids.retain(|id| id != &label.id);
        } else if !is_flag_only_label_ref(label_ref) {
            all_matched = false;
        }
    }

    for label_ref in add {
        if let Some(label) = refs.find(&labels, label_ref) {
            if !label_ids.iter().any(|id| id == &label.id) {
                label_ids.push(label.id.clone());
            }
        } else if !is_flag_only_label_ref(label_ref) {
            all_matched = false;
        }
    }

    state
        .store
        .set_message_labels(message_id, &label_ids, mxr_core::EventSource::User)
        .await?;
    apply_local_system_flag_effects(state, message_id, add, remove).await?;
    Ok((envelope.account_id, all_matched))
}

pub(crate) async fn reconcile_label_mutation_deferred(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    message_id: &mxr_core::MessageId,
    add: &[String],
    remove: &[String],
) -> Result<(), String> {
    if provider.mutates_labels_in_place() {
        let (_, all_matched) = persist_local_label_changes_deferred(state, message_id, add, remove)
            .await
            .map_err(|e| e.to_string())?;
        if !all_matched && !provider.capabilities().mutate.labels {
            state
                .sync_engine
                .sync_account(provider)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    } else {
        state
            .sync_engine
            .sync_account(provider)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub(crate) async fn reconcile_label_ids_deferred(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    message_id: &mxr_core::MessageId,
    add: &[String],
    remove: &[String],
) -> Result<(), String> {
    if provider.mutates_labels_in_place() {
        let (_, all_matched) =
            persist_label_changes_matching(state, message_id, add, remove, LabelRefs::ProviderIds)
                .await
                .map_err(|e| e.to_string())?;
        if !all_matched && !provider.capabilities().mutate.labels {
            state
                .sync_engine
                .sync_account(provider)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    } else {
        state
            .sync_engine
            .sync_account(provider)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub(crate) async fn reconcile_label_mutation(
    state: &AppState,
    provider: &dyn MailSyncProvider,
    message_id: &mxr_core::MessageId,
    add: &[String],
    remove: &[String],
) -> Result<(), String> {
    if provider.mutates_labels_in_place() {
        let all_matched = persist_local_label_changes(state, message_id, add, remove)
            .await
            .map_err(|e| e.to_string())?;
        if !all_matched && !provider.capabilities().mutate.labels {
            state
                .sync_engine
                .sync_account(provider)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    } else {
        state
            .sync_engine
            .sync_account(provider)
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn same_remote_message(candidate: &mxr_core::Envelope, original: &mxr_core::Envelope) -> bool {
    candidate.account_id == original.account_id
        && mxr_core::text::normalize_optional_message_id_header(
            candidate.message_id_header.as_deref(),
        ) == mxr_core::text::normalize_optional_message_id_header(
            original.message_id_header.as_deref(),
        )
        && candidate.subject == original.subject
        && candidate.from.email == original.from.email
        && candidate.date == original.date
        && candidate.size_bytes == original.size_bytes
}

async fn find_reconciled_message_id(
    state: &AppState,
    original: &mxr_core::Envelope,
    previous_message_id: &mxr_core::MessageId,
) -> Result<mxr_core::MessageId, String> {
    let mut candidates = if let Some(header) =
        mxr_core::text::normalize_optional_message_id_header(original.message_id_header.as_deref())
    {
        state
            .store
            .list_envelopes_by_message_id_header(&original.account_id, &header)
            .await
            .map_err(|e| e.to_string())?
    } else {
        state
            .store
            .list_envelopes_by_remote_fingerprint(
                &original.account_id,
                &original.subject,
                &original.from.email,
                original.date,
                original.size_bytes,
            )
            .await
            .map_err(|e| e.to_string())?
    };

    candidates.retain(|candidate| {
        candidate.id != *previous_message_id && same_remote_message(candidate, original)
    });

    match candidates.len() {
        1 => Ok(candidates.remove(0).id),
        0 => Err(format!(
            "Reconciled message not found after folder mutation for {previous_message_id}"
        )),
        _ => Err(format!(
            "Ambiguous reconciled message after folder mutation for {previous_message_id}"
        )),
    }
}

async fn reconcile_snoozed_message_id(
    state: &AppState,
    provider: &dyn mxr_core::MailSyncProvider,
    original: &mxr_core::Envelope,
    original_provider_ids: &std::collections::HashSet<String>,
    message_id: &mxr_core::MessageId,
) -> Result<mxr_core::MessageId, String> {
    if provider.mutates_labels_in_place() {
        reconcile_label_mutation(state, provider, message_id, &[], &["INBOX".to_string()]).await?;
        return Ok(message_id.clone());
    }

    let was_in_inbox = original
        .label_provider_ids
        .iter()
        .any(|label| label.eq_ignore_ascii_case("INBOX"));

    loop {
        let outcome = state
            .sync_engine
            .sync_account_with_outcome(provider)
            .await
            .map_err(|e| e.to_string())?;
        let current = state
            .store
            .get_envelope(message_id)
            .await
            .map_err(|e| e.to_string())?;
        let provider_ids = if current.is_some() {
            state
                .store
                .list_message_provider_ids(&original.account_id, message_id)
                .await
                .map_err(|e| e.to_string())?
        } else {
            Vec::new()
        };
        let confirmed_in_place = current.as_ref().is_some_and(|env| {
            !was_in_inbox
                || env.provider_id != original.provider_id
                || !env
                    .label_provider_ids
                    .iter()
                    .any(|label| label.eq_ignore_ascii_case("INBOX"))
                || provider_ids
                    .iter()
                    .any(|pid| !original_provider_ids.contains(pid))
        });
        if confirmed_in_place {
            return Ok(message_id.clone());
        }
        match find_reconciled_message_id(state, original, message_id).await {
            Ok(reconciled) => return Ok(reconciled),
            Err(error) => {
                if outcome.has_more {
                    continue;
                }
                return Err(error);
            }
        }
    }
}

pub(crate) async fn apply_snooze(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    wake_at: &chrono::DateTime<chrono::Utc>,
) -> Result<(), String> {
    if moved_existing_snooze(state, message_id, wake_at).await? {
        return Ok(());
    }
    let account_id = envelope_now(state, message_id).await?.account_id;
    let original_labels = state
        .store
        .get_message_label_ids(message_id)
        .await
        .map_err(|e| e.to_string())?;
    let provider = state.get_provider(Some(&account_id))?;
    let provider_guard = state.acquire_provider_operation(&account_id).await;
    if moved_existing_snooze(state, message_id, wake_at).await? {
        return Ok(());
    }
    provider_push::settle(state, provider.as_ref(), &provider_guard, message_id).await?;
    let envelope = envelope_now(state, message_id).await?;
    let provider_id = envelope.provider_id.clone();
    let original_provider_ids: std::collections::HashSet<String> = state
        .store
        .list_message_provider_ids(&envelope.account_id, message_id)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .collect();
    let snooze_mutation_id = uuid::Uuid::now_v7().to_string();
    provider
        .apply_mutation(
            &snooze_mutation_id,
            &mxr_core::Mutation::ModifyLabels {
                provider_message_id: provider_id.clone(),
                add: vec![],
                remove: vec!["INBOX".to_string()],
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().timestamp();
    if let Err(error) = state
        .store
        .record_mutation_applied(&snooze_mutation_id, &provider_id, &envelope.account_id, now)
        .await
    {
        tracing::warn!(%error, "snooze failed to record dedup row");
    }
    let snoozed_message_id = reconcile_snoozed_message_id(
        state,
        provider.as_ref(),
        &envelope,
        &original_provider_ids,
        message_id,
    )
    .await?;
    state
        .store
        .insert_snooze(&Snoozed {
            message_id: snoozed_message_id,
            account_id: envelope.account_id,
            snoozed_at: chrono::Utc::now(),
            wake_at: *wake_at,
            original_labels,
        })
        .await
        .map_err(|e| e.to_string())
}

async fn moved_existing_snooze(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    wake_at: &chrono::DateTime<chrono::Utc>,
) -> Result<bool, String> {
    let existing = state
        .store
        .get_snooze(message_id)
        .await
        .map_err(|e| e.to_string())?;
    let Some(existing) = existing else {
        return Ok(false);
    };
    state
        .store
        .insert_snooze(&Snoozed {
            wake_at: *wake_at,
            ..existing
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(true)
}

async fn envelope_now(
    state: &AppState,
    message_id: &mxr_core::MessageId,
) -> Result<mxr_core::Envelope, String> {
    state
        .store
        .get_envelope(message_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Message not found: {message_id}"))
}

pub(crate) async fn restore_snoozed_message(
    state: &AppState,
    snoozed: &Snoozed,
) -> Result<(), String> {
    let labels = state
        .store
        .list_labels_by_account(&snoozed.account_id)
        .await
        .map_err(|e| e.to_string())?;
    let restore_provider_ids: Vec<String> = labels
        .iter()
        .filter(|label| snoozed.original_labels.iter().any(|id| id == &label.id))
        .map(|label| label.provider_id.clone())
        .collect();

    let provider = state.get_provider(Some(&snoozed.account_id))?;
    let provider_guard = state.acquire_provider_operation(&snoozed.account_id).await;
    provider_push::settle(
        state,
        provider.as_ref(),
        &provider_guard,
        &snoozed.message_id,
    )
    .await?;
    let provider_id = envelope_now(state, &snoozed.message_id).await?.provider_id;
    let wake_mutation_id = uuid::Uuid::now_v7().to_string();
    provider
        .apply_mutation(
            &wake_mutation_id,
            &mxr_core::Mutation::ModifyLabels {
                provider_message_id: provider_id.clone(),
                add: restore_provider_ids.clone(),
                remove: vec![],
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    let now = chrono::Utc::now().timestamp();
    if let Err(error) = state
        .store
        .record_mutation_applied(&wake_mutation_id, &provider_id, &snoozed.account_id, now)
        .await
    {
        tracing::warn!(%error, "wake-from-snooze failed to record dedup row");
    }
    reconcile_label_mutation(
        state,
        provider.as_ref(),
        &snoozed.message_id,
        &restore_provider_ids,
        &[],
    )
    .await?;
    state
        .store
        .remove_snooze(&snoozed.message_id)
        .await
        .map_err(|e| e.to_string())
}

async fn materialize_attachment_file(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    attachment_id: &mxr_core::AttachmentId,
) -> Result<mxr_protocol::AttachmentFile, mxr_core::MxrError> {
    match materialize_attachment_capped(state, message_id, attachment_id, None).await? {
        Materialized::Written { file, .. } => Ok(file),
        Materialized::TooLarge { .. } => Err(mxr_core::MxrError::Provider(
            "attachment over its size cap".into(),
        )),
    }
}

pub(crate) enum Materialized {
    Written {
        file: mxr_protocol::AttachmentFile,
        bytes: u64,
    },
    /// The provider returned more than the cap: nothing was written.
    TooLarge { bytes: u64 },
}

pub(crate) async fn materialize_attachment_capped(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    attachment_id: &mxr_core::AttachmentId,
    cap: Option<u64>,
) -> Result<Materialized, mxr_core::MxrError> {
    let materialization = state
        .acquire_attachment_materialization(message_id, attachment_id)
        .await;
    let envelope = state
        .store
        .get_envelope(message_id)
        .await
        .map_err(|err| mxr_core::MxrError::Store(err.to_string()))?
        .ok_or_else(|| mxr_core::MxrError::NotFound(format!("message {message_id}")))?;

    let body = state.sync_engine.get_body(message_id).await?;
    let attachment = body
        .attachments
        .iter()
        .find(|attachment| &attachment.id == attachment_id)
        .cloned()
        .ok_or_else(|| mxr_core::MxrError::NotFound(format!("attachment {attachment_id}")))?;

    if let Some(path) = attachment.local_path.as_ref().filter(|path| path.exists()) {
        let on_disk = tokio::fs::metadata(path)
            .await
            .map_err(mxr_core::MxrError::Io)?
            .len();
        return Ok(Materialized::Written {
            file: mxr_protocol::AttachmentFile {
                attachment_id: attachment.id,
                filename: attachment.filename,
                path: path.display().to_string(),
            },
            bytes: on_disk,
        });
    }

    let bytes = fetch_attachment_bytes(state, &envelope, &attachment).await?;
    let written = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if cap.is_some_and(|cap| written > cap) {
        return Ok(Materialized::TooLarge { bytes: written });
    }

    let store = Arc::clone(&state.store);
    let semantic = state.semantic.clone();
    let target_dir = state.attachment_dir().join(message_id.as_str());
    let message_id = message_id.clone();
    let file = tokio::spawn(async move {
        let _materialization = materialization;
        let file = save_attachment(&store, &message_id, attachment, &target_dir, &bytes).await?;
        drop(_materialization);
        tokio::spawn(async move {
            if let Err(error) = semantic
                .enqueue_ingest_messages(std::slice::from_ref(&message_id))
                .await
            {
                tracing::warn!(%error, "semantic reindex of downloaded attachment failed to enqueue");
            }
        });
        Ok::<_, mxr_core::MxrError>(file)
    })
    .await
    .map_err(|error| mxr_core::MxrError::Io(std::io::Error::other(error)))??;
    Ok(Materialized::Written {
        file,
        bytes: written,
    })
}

pub(super) async fn fetch_attachment_bytes(
    state: &AppState,
    envelope: &mxr_core::Envelope,
    attachment: &mxr_core::AttachmentMeta,
) -> Result<Vec<u8>, mxr_core::MxrError> {
    let provider = state
        .get_provider(Some(&envelope.account_id))
        .map_err(mxr_core::MxrError::Provider)?;
    let _session = if provider.exclusive_session() {
        Some(state.acquire_provider_operation(&envelope.account_id).await)
    } else {
        None
    };
    provider
        .fetch_attachment(&envelope.provider_id, &attachment.provider_id)
        .await
}

#[cfg(test)]
type SavePauseGate = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[cfg(test)]
fn save_pause_gates(
) -> &'static std::sync::Mutex<std::collections::HashMap<mxr_core::AttachmentId, SavePauseGate>> {
    static GATES: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<mxr_core::AttachmentId, SavePauseGate>>,
    > = std::sync::OnceLock::new();
    GATES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(test)]
pub(crate) fn pause_attachment_save(
    attachment_id: mxr_core::AttachmentId,
) -> (
    tokio::sync::oneshot::Receiver<()>,
    tokio::sync::oneshot::Sender<()>,
) {
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    save_pause_gates()
        .lock()
        .expect("save pause gate lock poisoned")
        .insert(attachment_id, (entered_tx, release_rx));
    (entered_rx, release_tx)
}

struct UnrecordedFile(Option<std::path::PathBuf>);

impl Drop for UnrecordedFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

async fn save_attachment(
    store: &mxr_store::Store,
    message_id: &mxr_core::MessageId,
    attachment: mxr_core::AttachmentMeta,
    target_dir: &std::path::Path,
    bytes: &[u8],
) -> Result<mxr_protocol::AttachmentFile, mxr_core::MxrError> {
    use tokio::io::AsyncWriteExt;

    tokio::fs::create_dir_all(target_dir)
        .await
        .map_err(mxr_core::MxrError::Io)?;
    let filename = sanitized_attachment_filename(&attachment.filename, &attachment.id);
    let path = target_dir.join(format!("{}.{}", uuid::Uuid::now_v7(), filename));
    let temporary = target_dir.join(format!(".{}.{}.tmp", attachment.id, uuid::Uuid::now_v7()));
    let mut unrecorded = UnrecordedFile(Some(temporary.clone()));
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        options.mode(0o600);
    }
    let mut file = options
        .open(&temporary)
        .await
        .map_err(mxr_core::MxrError::Io)?;
    file.write_all(bytes)
        .await
        .map_err(mxr_core::MxrError::Io)?;
    file.sync_all().await.map_err(mxr_core::MxrError::Io)?;
    drop(file);
    set_private_file_permissions(&temporary).await?;
    tokio::fs::rename(&temporary, &path)
        .await
        .map_err(mxr_core::MxrError::Io)?;
    unrecorded.0 = Some(path.clone());
    #[cfg(test)]
    {
        let gate = save_pause_gates()
            .lock()
            .expect("save pause gate lock poisoned")
            .remove(&attachment.id);
        if let Some((entered, release)) = gate {
            let _ = entered.send(());
            let _ = release.await;
        }
    }
    let recorded = store
        .set_attachment_cache(
            message_id,
            &attachment.id,
            &path,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        )
        .await
        .map_err(|error| mxr_core::MxrError::Store(error.to_string()))?;
    if !recorded {
        drop(unrecorded);
        return Err(mxr_core::MxrError::NotFound(format!(
            "attachment {}",
            attachment.id
        )));
    }
    unrecorded.0 = None;

    Ok(mxr_protocol::AttachmentFile {
        attachment_id: attachment.id,
        filename: attachment.filename,
        path: path.display().to_string(),
    })
}

pub(super) async fn materialize_attachment_to_path(
    state: &AppState,
    message_id: &mxr_core::MessageId,
    attachment_id: &mxr_core::AttachmentId,
    destination: &std::path::Path,
) -> Result<mxr_protocol::AttachmentFile, mxr_core::MxrError> {
    let envelope = state
        .store
        .get_envelope(message_id)
        .await
        .map_err(|err| mxr_core::MxrError::Store(err.to_string()))?
        .ok_or_else(|| mxr_core::MxrError::NotFound(format!("message {message_id}")))?;

    let body = state.sync_engine.get_body(message_id).await?;
    let attachment = body
        .attachments
        .iter()
        .find(|attachment| &attachment.id == attachment_id)
        .cloned()
        .ok_or_else(|| mxr_core::MxrError::NotFound(format!("attachment {attachment_id}")))?;

    let bytes = match attachment.local_path.as_ref().filter(|path| path.exists()) {
        Some(cached) => tokio::fs::read(cached)
            .await
            .map_err(mxr_core::MxrError::Io)?,
        None => fetch_attachment_bytes(state, &envelope, &attachment).await?,
    };

    let destination = safe_attachment_destination(state, destination).await?;
    if let Some(parent) = destination.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(mxr_core::MxrError::Io)?;
        }
    }
    tokio::fs::write(&destination, bytes)
        .await
        .map_err(mxr_core::MxrError::Io)?;
    set_private_file_permissions(&destination).await?;

    Ok(mxr_protocol::AttachmentFile {
        attachment_id: attachment.id,
        filename: attachment.filename,
        path: destination.display().to_string(),
    })
}

async fn safe_attachment_destination(
    state: &AppState,
    destination: &Path,
) -> Result<PathBuf, mxr_core::MxrError> {
    if destination.file_name().is_none() {
        return Err(invalid_attachment_destination(
            "attachment destination must include a filename",
        ));
    }
    if tokio::fs::symlink_metadata(destination)
        .await
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        return Err(invalid_attachment_destination(
            "attachment destination must not be a symlink",
        ));
    }

    let destination = absolutize_without_parent(destination)?;
    let allowed_roots = allowed_attachment_destination_roots(state)?;
    if !allowed_roots
        .iter()
        .any(|root| destination.starts_with(root))
    {
        return Err(invalid_attachment_destination(
            "attachment destination must be under the configured download directory, current directory, or system temp directory",
        ));
    }

    if let Some(parent) = destination.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(mxr_core::MxrError::Io)?;
        let canonical_parent = tokio::fs::canonicalize(parent)
            .await
            .map_err(mxr_core::MxrError::Io)?;
        let canonical_roots = canonical_allowed_roots(&allowed_roots).await?;
        if !canonical_roots
            .iter()
            .any(|root| canonical_parent.starts_with(root))
        {
            return Err(invalid_attachment_destination(
                "attachment destination resolves outside allowed directories",
            ));
        }
    }

    Ok(destination)
}

fn allowed_attachment_destination_roots(
    state: &AppState,
) -> Result<Vec<PathBuf>, mxr_core::MxrError> {
    let config = state.config_snapshot();
    Ok(vec![
        absolutize_without_parent(&config.general.download_dir)?,
        absolutize_without_parent(&std::env::temp_dir())?,
        absolutize_without_parent(&std::env::current_dir().map_err(mxr_core::MxrError::Io)?)?,
    ])
}

async fn canonical_allowed_roots(roots: &[PathBuf]) -> Result<Vec<PathBuf>, mxr_core::MxrError> {
    let mut canonical = Vec::with_capacity(roots.len());
    for root in roots {
        match tokio::fs::canonicalize(root).await {
            Ok(path) => canonical.push(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                canonical.push(root.clone());
            }
            Err(error) => return Err(mxr_core::MxrError::Io(error)),
        }
    }
    Ok(canonical)
}

fn absolutize_without_parent(path: &Path) -> Result<PathBuf, mxr_core::MxrError> {
    let mut output = if path.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir().map_err(mxr_core::MxrError::Io)?
    };
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => output.push(prefix.as_os_str()),
            Component::RootDir => output.push(component.as_os_str()),
            Component::CurDir => {}
            Component::Normal(part) => output.push(part),
            Component::ParentDir => {
                return Err(invalid_attachment_destination(
                    "attachment destination must not contain parent-directory components",
                ));
            }
        }
    }
    Ok(output)
}

fn invalid_attachment_destination(message: &'static str) -> mxr_core::MxrError {
    mxr_core::MxrError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        message,
    ))
}

#[cfg(unix)]
async fn set_private_file_permissions(path: &Path) -> Result<(), mxr_core::MxrError> {
    use std::os::unix::fs::PermissionsExt;

    tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .await
        .map_err(mxr_core::MxrError::Io)
}

#[cfg(not(unix))]
async fn set_private_file_permissions(_path: &Path) -> Result<(), mxr_core::MxrError> {
    Ok(())
}

fn sanitized_attachment_filename(filename: &str, attachment_id: &mxr_core::AttachmentId) -> String {
    const MAX_ATTACHMENT_FILENAME_BYTES: usize = 200;
    const MAX_EXTENSION_BYTES: usize = 16;

    let candidate = std::path::Path::new(filename)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(filename);
    let sanitized: String = candidate
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '\0' => '_',
            _ if ch.is_control() => '_',
            _ => ch,
        })
        .collect();

    let sanitized = if sanitized.trim().is_empty()
        || is_special_attachment_path_component(&sanitized)
        || is_reserved_windows_attachment_name(&sanitized)
    {
        "attachment".to_string()
    } else {
        sanitized
    };

    // APFS limits individual path components to 255 bytes, and decoded MIME
    // attachment filenames can exceed that.
    let path = std::path::Path::new(&sanitized);
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| extension.len() <= MAX_EXTENSION_BYTES);
    let suffix = match extension {
        Some(extension) => format!("-{}.{}", attachment_id.as_str(), extension),
        None => format!("-{}", attachment_id.as_str()),
    };
    let max_stem_bytes = MAX_ATTACHMENT_FILENAME_BYTES.saturating_sub(suffix.len());
    let mut stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(&sanitized)
        .to_string();
    while stem.len() > max_stem_bytes {
        stem.pop();
    }
    format!("{stem}{suffix}")
}

fn is_special_attachment_path_component(filename: &str) -> bool {
    matches!(filename, "." | "..")
}

fn is_reserved_windows_attachment_name(filename: &str) -> bool {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(filename)
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn open_local_file(path: &str) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", path])
            .spawn()?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        anyhow::bail!("opening attachments is not supported on this platform")
    }
}

fn is_assistant_request(req: &Request) -> bool {
    matches!(
        req,
        Request::GetAssistantAvailability
            | Request::GetAssistantModels
            | Request::GetComposeModels
            | Request::SetAssistantModel { .. }
            | Request::AssistantSend { .. }
            | Request::AssistantDecide { .. }
            | Request::AssistantCancel { .. }
            | Request::SetAssistantAutoApprove { .. }
            | Request::ListAssistantConversations { .. }
            | Request::GetAssistantConversation { .. }
            | Request::GetAssistantStepRows { .. }
            | Request::DeleteAssistantConversation { .. }
    )
}

fn search_page_size_from_config(max_results: usize) -> u32 {
    u32::try_from(max_results).unwrap_or(u32::MAX).max(1)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod identity_activity_tests {
    use super::*;
    use mxr_protocol::AccountOperationResult;

    fn identity_request(dry_run: bool) -> Request {
        Request::SetAccountIdentity {
            key: "work".into(),
            color: None,
            tag: Some("W".into()),
            dry_run,
        }
    }

    fn operation(ok: bool) -> Response {
        Response::Ok {
            data: ResponseData::AccountOperation {
                result: AccountOperationResult {
                    ok,
                    saved: false,
                    summary: String::new(),
                    save: None,
                    auth: None,
                    sync: None,
                    send: None,
                    device_code_url: None,
                    device_code_user_code: None,
                    tls_cert_sha256: None,
                },
            },
        }
    }

    #[test]
    fn a_refused_account_operation_is_not_a_success() {
        assert!(!response_succeeded(&operation(false)));
        assert!(response_succeeded(&operation(true)));
    }

    #[test]
    fn an_identity_dry_run_is_read_only_and_a_real_edit_is_not() {
        assert!(request_is_read_only(&identity_request(true)));
        assert!(!request_is_read_only(&identity_request(false)));
    }
}

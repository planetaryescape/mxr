use crate::app::{self, App, AttachmentOperation};
use crate::local_state;
use crossterm::event::EventStream;
use futures::StreamExt;
use mxr_config::load_config;
use mxr_core::MxrError;
use mxr_sdk::types::UnsubscribePurgeStatusData;
use mxr_sdk::{ops, replies, Command, Error, Mxr, Operation, Reply};
use ratatui::crossterm::event::Event;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::account_workflow::{
    ipc_get_auth_session, ipc_start_auth_session, request_account_operation,
    run_account_save_workflow, selected_daemon_target,
};
use crate::accounts_helpers::load_accounts_page_accounts;
use crate::async_result::{AsyncResult, StatusSnapshot, UnsubscribeResultData};
use crate::compose_flow::{
    fetch_reply_context_dedicated, handle_compose_action, handle_compose_editor_status,
    handle_draft_edit_status, prepare_draft_edit, resume_reply_draft,
};
use crate::daemon_events::{
    apply_all_envelopes_refresh, apply_labels_refresh, apply_thread_context_loaded,
    apply_thread_gist_loaded, apply_thread_summary_loaded, format_mutation_failure,
    handle_daemon_event, handle_sync_batch, handle_sync_request_failed, mutation_verb_past,
    restore_mail_list_selection,
};
use crate::editor::{edit_tui_config, open_diagnostics_pane_details, open_tui_log_file};
use crate::ipc::{ipc_call, ipc_try};
use crate::local_io::{handle_result as handle_local_io_result, submit_bug_report_write};
use crate::runtime::{
    spawn_interactive, spawn_replaceable_request_worker, spawn_task_worker, submit_task,
    ReplaceableRequest, ReplaceableRequestKey,
};

const SUMMARY_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(150);

fn require_sync_all_protocol(protocol_version: u32) -> Result<(), MxrError> {
    if protocol_version < mxr_sdk::types::IPC_PROTOCOL_VERSION {
        return Err(MxrError::Ipc(format!(
            "Global sync requires daemon IPC protocol {}; running daemon uses {protocol_version}. Update or restart the daemon before retrying.",
            mxr_sdk::types::IPC_PROTOCOL_VERSION
        )));
    }
    Ok(())
}

fn archive_partial_undo(
    details: Option<serde_json::Value>,
    verb: &str,
) -> Option<app::PendingUndo> {
    let operation: mxr_sdk::types::ArchiveOperationData = serde_json::from_value(details?).ok()?;
    let count = operation
        .items
        .iter()
        .filter(|item| item.state == mxr_sdk::types::ArchiveItemStateData::Completed)
        .count() as u32;
    (operation.undo_available && count > 0).then(|| app::PendingUndo {
        action: app::UndoAction::Mutations(vec![operation.mutation_id]),
        verb_past: verb.into(),
        count,
        applied_at: std::time::Instant::now(),
    })
}

fn mutation_can_auto_retry(request: &Command) -> bool {
    !matches!(
        request,
        Command::SendDraft(ops::SendDraft { .. })
            | Command::SendStoredDraft(ops::SendStoredDraft { .. })
            | Command::SubmitArchive(ops::SubmitArchive { .. })
            | Command::RemoveHighlight(ops::RemoveHighlight { .. })
            | Command::Mutation(ops::Mutation {
                mutation: mxr_sdk::types::MutationCommand::Archive { .. },
                ..
            })
    )
}

fn run_with_terminal_suspended_with<
    Terminal,
    Events,
    RestoreTerminal,
    InitTerminal,
    InitEvents,
    Action,
    R,
>(
    terminal: &mut Terminal,
    events: &mut Option<Events>,
    restore_terminal: RestoreTerminal,
    init_terminal: InitTerminal,
    init_events: InitEvents,
    action: Action,
) -> R
where
    RestoreTerminal: FnOnce(),
    InitTerminal: FnOnce() -> Terminal,
    InitEvents: FnOnce() -> Events,
    Action: FnOnce() -> R,
{
    drop(events.take());
    restore_terminal();
    let result = action();
    *terminal = init_terminal();
    *events = Some(init_events());
    result
}

fn run_with_terminal_suspended<R>(
    terminal: &mut ratatui::DefaultTerminal,
    events: &mut Option<EventStream>,
    action: impl FnOnce() -> R,
) -> R {
    run_with_terminal_suspended_with(
        terminal,
        events,
        crate::terminal_session::restore,
        crate::terminal_session::init,
        EventStream::new,
        action,
    )
}

async fn spawn_outlook_auth_session(
    bg: &Mxr,
    result_tx: mpsc::UnboundedSender<AsyncResult>,
    account: mxr_sdk::types::AccountConfigData,
    reauthorize: bool,
) {
    use mxr_sdk::types::AuthSessionStateData;

    let session = match ipc_start_auth_session(bg, account, reauthorize).await {
        Ok(s) => s,
        Err(e) => {
            let _ = result_tx.send(AsyncResult::AccountOperation(Err(e)));
            return;
        }
    };

    let is_terminal = |s: &AuthSessionStateData| {
        matches!(
            s,
            AuthSessionStateData::Authorized
                | AuthSessionStateData::Failed
                | AuthSessionStateData::Cancelled
        )
    };

    if is_terminal(&session.state) {
        let _ = result_tx.send(AsyncResult::AuthSession(session));
        return;
    }

    let session_id = session.session_id.clone();
    let poll_interval = std::time::Duration::from_secs(session.poll_interval_secs.unwrap_or(5));

    const MAX_CONSECUTIVE_POLL_FAILURES: u32 = 5;
    let mut consecutive_failures = 0u32;

    loop {
        tokio::time::sleep(poll_interval).await;

        match ipc_get_auth_session(bg, session_id.clone()).await {
            Ok(updated) => {
                consecutive_failures = 0;
                let done = is_terminal(&updated.state);
                let _ = result_tx.send(AsyncResult::AuthSession(updated));
                if done {
                    break;
                }
            }
            Err(e) => {
                consecutive_failures += 1;
                if consecutive_failures >= MAX_CONSECUTIVE_POLL_FAILURES {
                    let _ = result_tx.send(AsyncResult::AccountOperation(Err(e)));
                    break;
                }
                tracing::debug!(error = %e, consecutive_failures, "auth session poll failed; retrying");
            }
        }
    }
}

async fn load_open_commitment_counts(
    bg: &Mxr,
    envelopes: Vec<mxr_core::Envelope>,
) -> std::collections::HashMap<(mxr_core::AccountId, mxr_core::ThreadId), u32> {
    let account_ids = envelopes
        .iter()
        .map(|envelope| envelope.account_id.clone())
        .collect::<std::collections::HashSet<_>>();
    let mut counts = std::collections::HashMap::new();

    for account_id in account_ids {
        let response = ipc_call(
            bg,
            ops::ListCommitments {
                account_id,
                email: None,
                status: Some(mxr_sdk::types::CommitmentStatusData::Open),
            },
        )
        .await;

        let Ok(commitments) = response else {
            continue;
        };

        for commitment in commitments {
            *counts
                .entry((commitment.account_id, commitment.thread_id))
                .or_insert(0) += 1;
        }
    }

    counts
}

fn format_platform_response(data: &Reply) -> String {
    match data {
        Reply::DraftSuggestion {
            body,
            model,
            voice_match,
            humanizer,
            rewrite_iterations,
            context_note,
            provenance,
            ..
        } => {
            let mut lines = vec![body.trim().to_string(), String::new()];
            match provenance {
                Some(provenance) => {
                    lines.push(provenance.summary_line());
                    lines.extend(provenance.source_lines());
                }
                None => lines.push(format!("Model: {model}")),
            }
            if let Some(note) = context_note {
                lines.push(note.clone());
            }
            if let Some(voice_match) = voice_match {
                lines.push(format!(
                    "Voice match: {:.0}% ({:?})",
                    voice_match.score * 100.0,
                    voice_match.confidence
                ));
                if !voice_match.notable_deltas.is_empty() {
                    lines.push(format!("Deltas: {}", voice_match.notable_deltas.join(", ")));
                }
            }
            if let Some(humanizer) = humanizer {
                lines.push(format!("Humanizer: {}/100", humanizer.score));
            }
            if *rewrite_iterations > 0 {
                lines.push(format!("Rewritten: {rewrite_iterations}x"));
            }
            lines.join("\n")
        }
        Reply::CommitmentList { commitments } => {
            if commitments.is_empty() {
                return "No open commitments.".into();
            }
            commitments
                .iter()
                .map(|commitment| {
                    let due = commitment
                        .by_when
                        .map(|date| {
                            let unverified = if commitment.date_unverified {
                                " (date unverified)"
                            } else {
                                ""
                            };
                            format!(" due {}{unverified}", date.format("%Y-%m-%d"))
                        })
                        .unwrap_or_default();
                    format!(
                        "- {:?} · {}{}\n  {}\n  id: {}",
                        commitment.direction,
                        commitment.who_owes,
                        due,
                        commitment.what,
                        commitment.id
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        Reply::UserVoice { profile } => match profile {
            Some(profile) => {
                let mut lines = vec![
                    format!("Samples: {} outbound messages", profile.msg_count_used),
                    format!("Formality: {:.2}", profile.formality_score),
                    format!("Average sentence: {:.1} words", profile.avg_sentence_len),
                    String::new(),
                    "Registers:".into(),
                ];
                for mode in &profile.register_modes {
                    lines.push(format!(
                        "- {:?}: formality {:.2}, avg sentence {:.1}, exemplars {}",
                        mode.register,
                        mode.formality_score,
                        mode.avg_sentence_len,
                        mode.exemplar_message_ids.len()
                    ));
                }
                lines.join("\n")
            }
            None => "No usable voice profile yet. Send more outbound mail, then rebuild.".into(),
        },
        Reply::HumanizerReport { report } => {
            format!(
                "Humanizer: {}/100\n{} hits",
                report.score,
                report.hits.len()
            )
        }
        Reply::HumanizedText {
            text,
            report,
            iterations,
            rewrite,
        } => {
            let by = rewrite
                .as_ref()
                .map_or_else(String::new, |rewrite| format!("\n{}", rewrite.label()));
            format!(
                "{}\n\nHumanizer: {}/100\nRewritten: {}x{by}",
                text.trim(),
                report.score,
                iterations
            )
        }
        Reply::ArchiveOperation { operation } => {
            let mut lines = vec![
                format!("Archive operation {}", operation.identity.operation_id),
                format!(
                    "Accepted: {}; running: {}",
                    operation.accepted, operation.running
                ),
            ];
            for item in &operation.items {
                lines.push(format!(
                    "{} {:?}: {}",
                    item.message_id,
                    item.state,
                    item.reason.as_deref().unwrap_or("")
                ));
            }
            if !operation.accepted {
                lines.push("Review retained. Open the command palette and choose Submit reviewed with this ID to apply this exact selection.".into());
            }
            lines.push("Unknown effects require reconciliation. Query again; never start a new operation to repeat them.".into());
            lines.join("\n")
        }
        Reply::SendOutcome {
            outcome: Some(outcome),
        } => {
            let state = match outcome.state {
                mxr_core::SendOutcomeState::Waiting => {
                    "Waiting for the mail provider; approved send retries automatically. Do not resend."
                }
                mxr_core::SendOutcomeState::Accepted => {
                    "Provider accepted this send. Do not resend."
                }
                mxr_core::SendOutcomeState::Unknown => "Acceptance uncertain. Do not resend.",
                mxr_core::SendOutcomeState::NotAccepted => {
                    "Provider did not accept this send. Review before a new attempt."
                }
            };
            format!(
                "{state}\n\nOperation: {}\nAccount: {}\nReviewed revision: {}\nRecovery: {}\n\nOpen the command palette and choose Check last send outcome to query this retained outcome again.",
                outcome.identity.operation_id,
                outcome.account_id,
                outcome.identity.expected_revision,
                outcome.recovery.as_ref().map(|status| serde_json::to_string(status).unwrap_or_default()).unwrap_or_default()
            )
        }
        Reply::SendOutcome { outcome: None } => {
            "No submission outcome recorded for this operation.".into()
        }
        Reply::SendRecoveryPreview { outcome, recoverable, reason, evidence_sha256 } => format!(
            "Recovery preview for {}\nRecoverable: {recoverable}\nReason: {reason}\nEvidence: {}\n\nNo mail was sent. {}",
            outcome.identity.operation_id, evidence_sha256.as_deref().unwrap_or("none"),
            if *recoverable { "Choose Resume previewed approved send in the command palette to retain this same operation for automatic retry." } else { "The unknown operation remains protected. Do not create a duplicate draft or send identity." }
        ),
        Reply::Ack => "Done.".into(),
        other => serde_json::to_string_pretty(other).unwrap_or_else(|_| format!("{other:?}")),
    }
}

pub async fn run() -> anyhow::Result<()> {
    let target = selected_daemon_target()?;
    let (result_tx, mut result_rx) = mpsc::unbounded_channel::<AsyncResult>();
    let bg = crate::ipc::connect(target, result_tx.clone()).await?;
    let config = load_config()?;
    let local_state = local_state::load();

    let mut app = App::from_config(&config);
    let config_path = mxr_config::config_file_path();
    if let Some(directory) = config_path.parent() {
        app.load_keybindings_from(directory);
    }
    if let Some(grants) = bg.remote_capabilities() {
        app.configure_paired_remote_session(grants);
    }
    app.compose.workspace_owner = bg.workspace();
    match crate::send_recovery_state::last() {
        Ok(identity) => {
            app.compose.last_send_identity = identity;
            app.compose.last_send_query = crate::send_recovery_state::last_query().ok().flatten();
        }
        Err(error) => app.push_toast(crate::app::Toast::error(format!(
            "Cannot read send recovery; do not resend: {error}"
        ))),
    }
    app.command_palette
        .palette
        .restore_recents_from_labels(&local_state.recent_action_labels);
    if config.accounts.is_empty() && !bg.is_remote() {
        app.accounts.page.refresh_pending = true;
    } else if app.is_paired_remote_read_only() {
        app.load(&bg).await?;
        app.apply(crate::action::Action::OpenMailboxScreen);
        app.status_message = Some(app.paired_remote_startup_status());
    } else {
        app.prepare_for_now_startup();
    }

    let mut terminal = crate::terminal_session::init();
    let _restore = crate::terminal_session::RestoreOnDrop;
    app.set_terminal_image_support(crate::terminal_images::TerminalImageSupport::detect());
    let mut events = Some(EventStream::new());

    let html_assets =
        crate::terminal_images::spawn_html_image_asset_worker(bg.clone(), result_tx.clone());
    let html_decodes = crate::terminal_images::spawn_html_image_decode_worker(result_tx.clone());
    {
        let result_tx = result_tx.clone();
        crate::deferred_html::install(move || {
            let _ = result_tx.send(AsyncResult::HtmlRendered);
        });
    }
    let replaceable = spawn_replaceable_request_worker(bg.clone(), result_tx.clone());
    let queued = spawn_task_worker(result_tx.clone());
    let bg_low = spawn_task_worker(result_tx.clone());
    let local_io = spawn_task_worker(result_tx.clone());
    let assistant_io = spawn_task_worker(result_tx.clone());

    loop {
        crate::daemon_events::release_deferred_startup_mail_lists(&mut app);
        crate::local_io::submit_pending_work(&mut app, &local_io);

        if std::mem::take(&mut app.pending_suspend) {
            run_with_terminal_suspended(
                &mut terminal,
                &mut events,
                crate::terminal_session::suspend_process,
            );
        }

        if app.diagnostics.pending_config_edit {
            app.diagnostics.pending_config_edit = false;
            let result = run_with_terminal_suspended(&mut terminal, &mut events, || {
                edit_tui_config(&mut app)
            });
            match result {
                Ok(message) => {
                    app.status_message = Some(message);
                }
                Err(error) => {
                    app.modals.error = Some(app::ErrorModalState::new(
                        "Config Reload Failed",
                        format!(
                            "Config could not be reloaded after editing.\n\n{error}\n\nFix the file and run Edit Config again."
                        ),
                    ));
                    app.status_message = Some(format!("Config reload failed: {error}"));
                }
            }
        }
        if app.diagnostics.pending_log_open {
            app.diagnostics.pending_log_open = false;
            let result = run_with_terminal_suspended(&mut terminal, &mut events, open_tui_log_file);
            match result {
                Ok(message) => {
                    app.status_message = Some(message);
                }
                Err(error) => {
                    app.modals.error = Some(app::ErrorModalState::new(
                        "Open Logs Failed",
                        format!(
                            "The log file could not be opened.\n\n{error}\n\nCheck that the daemon has created the log file and try again."
                        ),
                    ));
                    app.status_message = Some(format!("Open logs failed: {error}"));
                }
            }
        }
        if let Some(pane) = app.diagnostics.pending_details.take() {
            let result = run_with_terminal_suspended(&mut terminal, &mut events, || {
                open_diagnostics_pane_details(&app.diagnostics.page, pane)
            });
            match result {
                Ok(message) => {
                    app.status_message = Some(message);
                }
                Err(error) => {
                    app.modals.error = Some(app::ErrorModalState::new(
                        "Diagnostics Open Failed",
                        format!(
                            "The diagnostics source could not be opened.\n\n{error}\n\nTry refresh first, then open details again."
                        ),
                    ));
                    app.status_message = Some(format!("Open diagnostics failed: {error}"));
                }
            }
        }

        if !app.mailbox.priority_body_fetches.is_empty() {
            let ids = std::mem::take(&mut app.mailbox.priority_body_fetches);
            for id in &ids {
                app.mailbox
                    .queued_body_fetches
                    .retain(|queued| queued != id);
            }
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                let requested = ids;
                let result = ipc_call(
                    &bg,
                    ops::ListBodies {
                        message_ids: requested.clone(),
                    },
                )
                .await
                .map(|replies::Bodies { bodies, failures }| (bodies, failures));
                AsyncResult::Bodies { requested, result }
            });
        }
        if !app.mailbox.queued_body_fetches.is_empty() {
            let ids = std::mem::take(&mut app.mailbox.queued_body_fetches);
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let requested = ids;
                let result = ipc_call(
                    &bg,
                    ops::ListBodies {
                        message_ids: requested.clone(),
                    },
                )
                .await
                .map(|replies::Bodies { bodies, failures }| (bodies, failures));
                AsyncResult::Bodies { requested, result }
            });
        }

        if !app.queued_html_image_asset_fetches.is_empty() {
            let ids = std::mem::take(&mut app.queued_html_image_asset_fetches);
            for message_id in ids {
                app.in_flight_html_image_asset_requests
                    .insert(message_id.clone());
                let allow_remote = app.mailbox.remote_content_enabled;
                let _ = html_assets.send(crate::terminal_images::HtmlImageAssetRequest {
                    message_id,
                    allow_remote,
                });
            }
        }

        if !app.queued_html_image_decodes.is_empty() {
            let keys = std::mem::take(&mut app.queued_html_image_decodes);
            for key in keys {
                let path = app
                    .html_image_assets
                    .get(&key.message_id)
                    .and_then(|assets| assets.get(&key.source))
                    .and_then(|entry| entry.asset.path.clone());
                if let Some(path) = path {
                    let _ = html_decodes
                        .send(crate::terminal_images::HtmlImageDecodeRequest { key, path });
                }
            }
        }

        if let Some(thread_id) = app.mailbox.pending_thread_fetch.take() {
            app.mailbox.in_flight_thread_fetch = Some(thread_id.clone());
            app.mailbox.thread_request_id = app.mailbox.thread_request_id.wrapping_add(1);
            let _ = replaceable.send(ReplaceableRequest::Thread {
                thread_id,
                request_id: app.mailbox.thread_request_id,
                enqueued_at: Instant::now(),
            });
        }

        terminal.draw(|frame| app.draw(frame))?;

        let timeout = if app.input_pending() {
            std::time::Duration::from_millis(500)
        } else {
            std::time::Duration::from_secs(60)
        };
        let timeout = app.next_background_timeout(timeout);

        if let Some(pending) = app.search.pending.take() {
            let _ = replaceable.send(ReplaceableRequest::Search(pending));
        }

        if let Some(pending) = app.search.pending_count.take() {
            let _ = replaceable.send(ReplaceableRequest::SearchCount(pending));
        }

        if let Some(pending) = app.modals.pending_unsubscribe_action.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = if pending.archive_message_ids.is_empty() {
                    let unsubscribe_resp = ipc_call(
                        &bg,
                        ops::Unsubscribe {
                            message_id: pending.message_id.clone(),
                        },
                    )
                    .await;
                    match unsubscribe_resp {
                        Ok(replies::UnsubscribeReply::Done) => Ok(UnsubscribeResultData {
                            archived_ids: Vec::new(),
                            message: format!("Unsubscribed from {}", pending.sender_email),
                        }),
                        Ok(replies::UnsubscribeReply::OpenPage { url }) => {
                            Ok(UnsubscribeResultData {
                                archived_ids: Vec::new(),
                                message: format!(
                                    "Open {url} to finish unsubscribing from {}",
                                    pending.sender_email
                                ),
                            })
                        }
                        Err(error) => Err(error),
                    }
                } else {
                    let purge_resp = ipc_call(
                        &bg,
                        ops::UnsubscribePurge {
                            address: pending.sender_email.clone(),
                            account_id: Some(pending.account_id.clone()),
                            dry_run: false,
                            archive_on_no_method: false,
                            preview_token: None,
                        },
                    )
                    .await;
                    match purge_resp {
                        Ok(result) => {
                            let undo = result
                                .mutation_id
                                .as_ref()
                                .map(|id| format!(" (undo: {id})"))
                                .unwrap_or_default();
                            let (count, sender) = (result.archived_count, &pending.sender_email);
                            let message = if result.status == UnsubscribePurgeStatusData::OpenPage {
                                let page =
                                    result.open_url.as_deref().unwrap_or("the sender's page");
                                Ok(format!(
                                    "Cleared {count} messages from {sender}. Open {page} to finish unsubscribing{undo}"
                                ))
                            } else if count > 0 {
                                Ok(format!(
                                    "Unsubscribed and cleared {count} messages from {sender}{undo}"
                                ))
                            } else {
                                Err(MxrError::Ipc(result.error.unwrap_or_else(|| {
                                    "unsubscribe-and-clear did not archive messages".into()
                                })))
                            };
                            message.map(|message| UnsubscribeResultData {
                                archived_ids: result.message_ids,
                                message,
                            })
                        }
                        Err(error) => Err(error),
                    }
                };
                AsyncResult::Unsubscribe(result)
            });
        }

        if app.rules.page.refresh_pending {
            app.rules.page.refresh_pending = false;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(&bg, ops::ListRules).await;
                AsyncResult::Rules(result)
            });
        }

        if app.pending_snippets_refresh {
            app.pending_snippets_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(&bg, ops::ListSnippets).await;
                AsyncResult::SnippetsList(result)
            });
        }

        if app.pending_reply_queue_refresh {
            app.pending_reply_queue_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(&bg, ops::ListReplyQueue).await;
                AsyncResult::ReplyQueueList(result)
            });
        }

        if app.pending_drafts_refresh {
            app.pending_drafts_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let resp = ipc_call(&bg, ops::ListDrafts).await;
                let result = match resp {
                    Ok(drafts) => {
                        let sends = ipc_call(&bg, ops::ListScheduledSends { account_id: None })
                            .await
                            .unwrap_or_default();
                        Ok((drafts, sends))
                    }
                    Err(e) => Err(e),
                };
                AsyncResult::StoredDraftsLoaded(result)
            });
        }

        if let Some(draft) = app.pending_draft_edit_request.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                AsyncResult::DraftEditReady(prepare_draft_edit(&bg, draft).await)
            });
        }

        if let Some(resume) = app.pending_reply_draft_resume.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                AsyncResult::DraftEditReady(resume_reply_draft(&bg, resume).await)
            });
        }

        if let Some(operation) = app.pending_draft_operation.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                match operation {
                    app::StoredDraftOperation::Delete { draft } => {
                        let draft_id = draft.id.clone();
                        let result = ipc_call(
                            &bg,
                            ops::DeleteDraft {
                                expected_revision: draft.revision,
                                draft_id: draft.id,
                            },
                        )
                        .await;
                        AsyncResult::StoredDraftDeleted { draft_id, result }
                    }
                    app::StoredDraftOperation::CancelSchedule { draft, .. } => {
                        let draft_id = draft.id.clone();
                        let result = ipc_call(
                            &bg,
                            ops::CancelScheduledSend {
                                draft_id: draft.id,
                                undo_window: false,
                            },
                        )
                        .await;
                        AsyncResult::StoredDraftUnscheduled { draft_id, result }
                    }
                    app::StoredDraftOperation::Push { draft, provider } => {
                        let draft_id = draft.id.clone();
                        let result = ipc_call(&bg, ops::SaveDraftToServer { draft })
                            .await
                            .map(|_| ());
                        AsyncResult::StoredDraftPushed {
                            draft_id,
                            provider,
                            result,
                        }
                    }
                }
            });
        }

        if app.pending_deliveries_refresh {
            app.pending_deliveries_refresh = false;
            let filter = app.deliveries.filter.as_str().to_string();
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::ListDeliveries {
                        account_id: None,
                        filter: Some(filter),
                    },
                )
                .await;
                AsyncResult::DeliveriesList(result)
            });
        }

        if let Some(change) = app.pending_delivery_change.take() {
            let filter = app.deliveries.filter.as_str().to_string();
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let changed = ipc_call(&bg, change.request.clone()).await.map(|_| ());
                let result = ipc_call(
                    &bg,
                    ops::ListDeliveries {
                        account_id: None,
                        filter: Some(filter),
                    },
                )
                .await;
                AsyncResult::DeliveryChanged {
                    change,
                    changed,
                    result,
                }
            });
        }

        if let Some(thread_id) = app.pending_assistant_thread_open.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::GetThread {
                        thread_id,
                        window: None,
                    },
                )
                .await
                .map(|replies::Thread { messages, .. }| messages);
                AsyncResult::AssistantThreadOpened(result)
            });
        }

        if let Some(thread_id) = app.pending_delivery_open.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::GetThread {
                        thread_id,
                        window: None,
                    },
                )
                .await
                .map(|replies::Thread { messages, .. }| messages);
                AsyncResult::DeliveryThreadOpened(result)
            });
        }

        if app.pending_activity_refresh {
            app.pending_activity_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::ListActivity {
                        filter: mxr_sdk::types::ActivityFilter {
                            since: Some(chrono::Utc::now().timestamp_millis() - 86_400_000),
                            ..Default::default()
                        },
                        limit: 100,
                        cursor: None,
                    },
                )
                .await
                .map(|replies::ActivityEntries { entries, .. }| entries);
                AsyncResult::ActivityList(result)
            });
        }

        if app.pending_activity_pause_toggle {
            app.pending_activity_pause_toggle = false;
            let bg = bg.clone();
            let now_paused = app.modals.activity.paused;
            let _ = submit_task(&queued, async move {
                let resp = if now_paused {
                    ipc_call(&bg, ops::ResumeActivity).await
                } else {
                    ipc_call(&bg, ops::PauseActivity { until_ts: None }).await
                };
                let result = resp.map(|()| !now_paused);
                AsyncResult::ActivityPauseToggled(result)
            });
        }

        if let Some(account_id) = app.pending_screener_refresh.take() {
            let bg = bg.clone();
            let captured_account = account_id.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::ListScreenerQueue {
                        account_id: account_id.clone(),
                        limit: 100,
                        all_senders: false,
                    },
                )
                .await;
                AsyncResult::ScreenerQueueLoaded {
                    account_id: captured_account,
                    result,
                }
            });
        }

        for decision in std::mem::take(&mut app.pending_screener_decisions) {
            let bg = bg.clone();
            let captured_account = decision.account_id.clone();
            let captured_email = decision.sender_email.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::SetScreenerDecision {
                        account_id: decision.account_id,
                        sender_email: decision.sender_email,
                        disposition: decision.disposition,
                        route_label: None,
                    },
                )
                .await
                .map(|_| ());
                AsyncResult::ScreenerDecisionApplied {
                    account_id: captured_account,
                    sender_email: captured_email,
                    result,
                }
            });
        }

        if let Some((account_id, email)) = app.pending_sender_profile_request.take() {
            let bg = bg.clone();
            let captured_email = email.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::GetSenderProfile {
                        account_id,
                        email: email.clone(),
                    },
                )
                .await;
                AsyncResult::SenderProfileLoaded {
                    email: captured_email,
                    result: Box::new(result),
                }
            });
        }

        if let Some((thread_id, deadline)) = app.pending_summary_debounce.as_ref() {
            if tokio::time::Instant::now() >= *deadline {
                let thread_id = thread_id.clone();
                app.pending_summary_debounce = None;
                let eligible = app
                    .mailbox
                    .viewed_thread
                    .as_ref()
                    .is_some_and(|thread| thread.id == thread_id)
                    && crate::app::auto_summary_eligible(
                        &app.mailbox.viewed_thread_messages,
                        &app.mailbox.body_cache,
                    );
                if eligible
                    && !app.mailbox.thread_summary_in_flight.contains(&thread_id)
                    && !app
                        .pending_summary_requests
                        .iter()
                        .any(|pending| pending == &thread_id)
                {
                    let _ = app.queue_thread_summary(thread_id);
                }
            }
        }

        if let Some(thread_id) = app.pending_summary_requests.pop_front() {
            let bg = bg.clone();
            let captured_id = thread_id.clone();
            let result_tx = result_tx.clone();
            tokio::spawn(async move {
                let resp = tokio::time::timeout(
                    SUMMARY_REQUEST_TIMEOUT,
                    bg.call_dedicated(ops::SummarizeThread {
                        thread_id: thread_id.clone(),
                    }),
                )
                .await;
                let result = match resp {
                    Ok(Ok(replies::ThreadSummary { text, model })) => Ok((text, model)),
                    Ok(Err(e)) => Err(e.into()),
                    Err(_) => Err(MxrError::Ipc(format!(
                        "summary request timed out after {}s",
                        SUMMARY_REQUEST_TIMEOUT.as_secs()
                    ))),
                };
                let _ = result_tx.send(AsyncResult::ThreadSummaryLoaded {
                    thread_id: captured_id,
                    result,
                });
            });
        }

        if let Some(message_id) = app.pending_promise_check.take() {
            if app.has_remote_capability(mxr_core::RemoteCapability::MailAi) {
                let bg = bg.clone();
                let result_tx = result_tx.clone();
                tokio::spawn(async move {
                    let resp = bg
                        .call_dedicated(ops::DetectPromises {
                            source: mxr_sdk::types::PromiseSourceData::SentMessage {
                                message_id: message_id.clone(),
                            },
                            now: None,
                            time_zone: None,
                        })
                        .await;
                    let result = match resp {
                        Ok(detection) => Ok(Box::new(detection)),
                        Err(e) => Err(e.into()),
                    };
                    let _ = result_tx.send(AsyncResult::PromisesDetected { message_id, result });
                });
            }
        }

        if let Some(thread_id) = app.pending_thread_context.take() {
            let bg = bg.clone();
            let result_tx = result_tx.clone();
            tokio::spawn(async move {
                let resp = bg
                    .call_dedicated(ops::GetThreadContext {
                        thread_id: thread_id.clone(),
                    })
                    .await;
                let result = match resp {
                    Ok(context) => Ok(Box::new(context)),
                    Err(e) => Err(e.into()),
                };
                let _ = result_tx.send(AsyncResult::ThreadContextLoaded { thread_id, result });
            });
        }

        if let Some((thread_id, deadline)) = app.pending_gist_debounce.as_ref() {
            if tokio::time::Instant::now() >= *deadline {
                let thread_id = thread_id.clone();
                app.pending_gist_debounce = None;
                if app.has_remote_capability(mxr_core::RemoteCapability::MailAi) {
                    let bg = bg.clone();
                    let result_tx = result_tx.clone();
                    tokio::spawn(async move {
                        let resp = tokio::time::timeout(
                            SUMMARY_REQUEST_TIMEOUT,
                            bg.call_dedicated(ops::GetThreadGist {
                                thread_id: thread_id.clone(),
                                refresh: false,
                            }),
                        )
                        .await;
                        let result = match resp {
                            Ok(Ok(gist)) => Ok(Box::new(gist)),
                            Ok(Err(e)) => Err(e.into()),
                            Err(_) => Err(MxrError::Ipc("gist request timed out".into())),
                        };
                        let _ = result_tx.send(AsyncResult::ThreadGistLoaded { thread_id, result });
                    });
                }
            }
        }

        let now = std::time::Instant::now();
        if app.row_gists.due(now) {
            let candidates = app.row_gist_candidates();
            if let Some(thread_ids) = app.row_gists.take_request(candidates, now) {
                let epoch = app.row_gists.epoch();
                let bg = bg.clone();
                let result_tx = result_tx.clone();
                let generate_gists = app.has_remote_capability(mxr_core::RemoteCapability::MailAi);
                tokio::spawn(async move {
                    let resp = bg
                        .call_dedicated(ops::GetThreadGists {
                            thread_ids: thread_ids.clone(),
                            generate: generate_gists,
                            automated: false,
                        })
                        .await;
                    let result = match resp {
                        Ok(batch) => Ok(Box::new(batch)),
                        Err(e) => Err(e.into()),
                    };
                    let _ = result_tx.send(AsyncResult::RowGistsLoaded {
                        thread_ids,
                        epoch,
                        result,
                    });
                });
            }
        }

        if let Some(rule) = app.rules.pending_detail.take() {
            app.rules.detail_request_id = app.rules.detail_request_id.wrapping_add(1);
            let _ = replaceable.send(ReplaceableRequest::RuleDetail {
                rule,
                request_id: app.rules.detail_request_id,
                enqueued_at: Instant::now(),
            });
        }

        if let Some(rule) = app.rules.pending_history.take() {
            app.rules.history_request_id = app.rules.history_request_id.wrapping_add(1);
            let _ = replaceable.send(ReplaceableRequest::RuleHistory {
                rule,
                request_id: app.rules.history_request_id,
                enqueued_at: Instant::now(),
            });
        }

        if let Some((form, delete)) = app.rules.pending_category_preview.take() {
            let bg = bg.clone();
            app.rules.dry_run_request_id = app.rules.dry_run_request_id.wrapping_add(1);
            let request_id = app.rules.dry_run_request_id;
            let _ = submit_task(&queued, async move {
                let result = match ipc_call(
                    &bg,
                    ops::RuleCategories {
                        form: form.clone(),
                        preview_token: None,
                        delete,
                    },
                )
                .await
                {
                    Ok(preview) => category_preview_json(preview, form).map(|p| vec![p]),
                    Err(e) => Err(e),
                };
                AsyncResult::RuleDryRun { request_id, result }
            });
        }
        if let Some((form, token, delete)) = app.rules.pending_category_apply.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = match ipc_call(
                    &bg,
                    ops::RuleCategories {
                        form: form.clone(),
                        preview_token: Some(token),
                        delete,
                    },
                )
                .await
                {
                    Ok(preview) => category_preview_json(preview, form),
                    Err(e) => Err(e),
                };
                AsyncResult::RuleTreatment(result)
            });
        }
        if let Some(form) = app.rules.pending_sorting_preview.take() {
            let bg = bg.clone();
            app.rules.dry_run_request_id = app.rules.dry_run_request_id.wrapping_add(1);
            let request_id = app.rules.dry_run_request_id;
            let _ = submit_task(&queued, async move {
                let result = match ipc_call(
                    &bg,
                    ops::RuleTreatment {
                        form: form.clone(),
                        preview_token: None,
                    },
                )
                .await
                {
                    Ok(preview) => match serde_json::to_value(preview) {
                        Ok(mut preview) => match serde_json::to_value(form) {
                            Ok(form) => {
                                preview["form"] = form;
                                Ok(vec![preview])
                            }
                            Err(e) => Err(MxrError::Ipc(e.to_string())),
                        },
                        Err(e) => Err(MxrError::Ipc(e.to_string())),
                    },
                    Err(e) => Err(e),
                };
                AsyncResult::RuleDryRun { request_id, result }
            });
        }
        if let Some(rule) = app.rules.pending_dry_run.take() {
            let bg = bg.clone();
            app.rules.dry_run_request_id = app.rules.dry_run_request_id.wrapping_add(1);
            let request_id = app.rules.dry_run_request_id;
            let _ = submit_task(&queued, async move {
                let result = async {
                    let form = ipc_call(&bg, ops::GetRuleForm { rule: rule.clone() }).await?;
                    if form.action.split([',', ';']).any(|v| {
                        v.trim().starts_with("add-category:")
                            || v.trim().starts_with("remove-category:")
                    }) {
                        let preview = ipc_call(
                            &bg,
                            ops::RuleCategories {
                                form: form.clone(),
                                preview_token: None,
                                delete: false,
                            },
                        )
                        .await?;
                        return category_preview_json(preview, form).map(|p| vec![p]);
                    }
                    if form.action.contains("treatment:") {
                        let preview = ipc_call(
                            &bg,
                            ops::RuleTreatment {
                                form: form.clone(),
                                preview_token: None,
                            },
                        )
                        .await?;
                        let mut preview = serde_json::to_value(preview)
                            .map_err(|e| MxrError::Ipc(e.to_string()))?;
                        preview["form"] =
                            serde_json::to_value(form).map_err(|e| MxrError::Ipc(e.to_string()))?;
                        return Ok(vec![preview]);
                    }
                    ipc_call(
                        &bg,
                        ops::DryRunRules {
                            rule: Some(rule),
                            all: false,
                            after: None,
                        },
                    )
                    .await
                }
                .await;
                AsyncResult::RuleDryRun { request_id, result }
            });
        }
        if let Some((form, token)) = app.rules.pending_treatment.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = match ipc_call(
                    &bg,
                    ops::RuleTreatment {
                        form,
                        preview_token: Some(token),
                    },
                )
                .await
                {
                    Ok(preview) => {
                        serde_json::to_value(preview).map_err(|e| MxrError::Ipc(e.to_string()))
                    }
                    Err(e) => Err(e),
                };
                AsyncResult::RuleTreatment(result)
            });
        }

        if let Some(rule) = app.rules.pending_form_load.take() {
            app.rules.form_request_id = app.rules.form_request_id.wrapping_add(1);
            let _ = replaceable.send(ReplaceableRequest::RuleForm {
                rule,
                request_id: app.rules.form_request_id,
                enqueued_at: Instant::now(),
            });
        }

        if let Some(rule) = app.rules.pending_delete.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(&bg, ops::DeleteRule { rule }).await.map(|_| ());
                AsyncResult::RuleDeleted(result)
            });
        }

        if let Some(rule) = app.rules.pending_upsert.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(&bg, ops::UpsertRule { rule }).await;
                AsyncResult::RuleUpsert(result)
            });
        }

        if app.rules.pending_form_save {
            app.rules.pending_form_save = false;
            let bg = bg.clone();
            let account_id = app.rules.page.form.account_id.clone();
            let existing_rule = app.rules.page.form.existing_rule.clone();
            let name = app.rules.page.form.name.clone();
            let condition = app.rules.page.form.condition.clone();
            let action = app.rules.page.form.action.clone();
            let priority = app.rules.page.form.priority.parse::<i32>().unwrap_or(100);
            let enabled = app.rules.page.form.enabled;
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::UpsertRuleForm {
                        account_id,
                        existing_rule,
                        name,
                        condition,
                        action,
                        priority,
                        enabled,
                    },
                )
                .await;
                AsyncResult::RuleUpsert(result)
            });
        }

        let saved_search_dispatch = app.take_pending_saved_search_dispatch();
        if !saved_search_dispatch.is_empty() {
            let total = saved_search_dispatch.len();
            for (index, request) in saved_search_dispatch.into_iter().enumerate() {
                let bg = bg.clone();
                let is_last = index + 1 == total;
                let _ = submit_task(&queued, async move {
                    let result: Result<(), MxrError> = ipc_call(&bg, request).await.map(|_| ());
                    let _ = is_last;
                    AsyncResult::SavedSearchMutation(result)
                });
            }
            app.modals.pending_saved_search_refresh = true;
        }

        if app.modals.pending_saved_search_refresh
            && app.modals.pending_saved_search_dispatch.is_empty()
        {
            app.modals.pending_saved_search_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let result: Result<Vec<mxr_core::types::SavedSearch>, MxrError> =
                    ipc_call(&bg, ops::ListSavedSearches).await;
                AsyncResult::SavedSearchListRefreshed(result)
            });
        }

        let category_requests = std::mem::take(&mut app.pending_category_requests);
        for (generation, request) in category_requests {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let report_if_stale = matches!(
                    &request,
                    Command::UndoCategoryMembership(ops::UndoCategoryMembership { .. })
                        | Command::ApplyCategoryMembership(ops::ApplyCategoryMembership { .. })
                );
                let view_category_id = match &request {
                    Command::ListCategoryMessages(ops::ListCategoryMessages {
                        category_id,
                        ..
                    }) => Some(category_id.clone()),
                    _ => None,
                };
                let result = ipc_call(&bg, request).await.map(Box::new);
                AsyncResult::PersonalCategory {
                    generation,
                    report_if_stale,
                    view_category_id,
                    result,
                }
            });
        }

        let semantic_dispatch = app.take_pending_semantic_dispatch();
        for request in semantic_dispatch {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result: Result<(), MxrError> = ipc_call(&bg, request).await.map(|_| ());
                AsyncResult::SemanticOperationResult(result)
            });
        }

        if let Some(message_ids) = app.pending_archive_preview.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = async {
                    let journal = mxr_sdk::ArchiveJournal::new(&mxr_config::data_dir())
                        .map_err(|error| MxrError::Ipc(error.to_string()))?;
                    let operation = bg.preview_archive(&journal, message_ids).await?;
                    Ok(format_platform_response(&Reply::ArchiveOperation {
                        operation,
                    }))
                }
                .await;
                AsyncResult::PlatformModalLoaded {
                    send_recovery_preview: None,
                    compose: None,
                    title: "Archive preview".into(),
                    result,
                }
            });
        }

        let platform_dispatch = app.take_pending_platform_dispatch();
        for pending in platform_dispatch {
            let bg = bg.clone();
            let title = pending.title.clone();
            let compose_assist = pending.compose_assist.clone();
            let compose_model = match &pending.request {
                Command::ComposeAssist(ops::ComposeAssist { model, .. }) => model.clone(),
                _ => None,
            };
            let compose_assist_request_id = pending.compose_assist_request_id.unwrap_or_default();
            let compose_model_picker = pending.compose_model_picker.clone();
            let compose_assist_accept = pending.compose_assist_accept.clone();
            let compose_assist_reopen_editor = pending.compose_assist_reopen_editor;
            let result_tx_inner = result_tx.clone();
            let _ = submit_task(&queued, async move {
                let mut pending = pending;
                let compose = pending.compose.clone();
                let result = async {
                    if let Some((account, identity, draft_id)) =
                        crate::compose_persistence::prepare_compose_schedule(&bg, &mut pending)
                            .await?
                    {
                        let _ = result_tx_inner.send(AsyncResult::ScheduledIdentityRetained(
                            account, identity, draft_id,
                        ));
                    }
                    for request in pending.prelude.drain(..) {
                        match ipc_call(&bg, request).await {
                            Ok(_) => {}
                            Err(e) => {
                                return Err(e);
                            }
                        }
                    }
                    ipc_call(&bg, pending.request).await
                }
                .await;
                if let Some((pending, purpose)) = compose_model_picker {
                    let result = result.and_then(answer_to::<ops::GetComposeModels>);
                    return AsyncResult::ComposeModelsLoaded {
                        pending,
                        purpose,
                        result,
                    };
                }
                if let Some(compose) = compose_assist {
                    let proposal = result.and_then(answer_to::<ops::ComposeAssist>);
                    return AsyncResult::ComposeAssistLoaded {
                        pending: compose,
                        model: compose_model,
                        request_id: compose_assist_request_id,
                        result: proposal,
                    };
                }
                if let Some(compose) = compose_assist_accept {
                    let accepted = match result.and_then(answer_to::<ops::GetDraft>) {
                        Ok(draft) => {
                            let context = mxr_sdk::types::DraftSafetyContextData {
                                mode: mxr_sdk::types::DraftSafetyModeData::Check,
                                reply_all: matches!(
                                    compose.intent,
                                    mxr_core::DraftIntent::ReplyAll
                                ),
                                original_message_id: None,
                                thread_id: compose
                                    .fm
                                    .thread_id
                                    .as_ref()
                                    .and_then(|id| id.parse().ok()),
                                allow_llm: true,
                                proposed_send_at: Some(chrono::Utc::now()),
                            };
                            let safety = ipc_call(
                                &bg,
                                ops::CheckDraftSafety {
                                    draft: draft.clone(),
                                    context,
                                },
                            )
                            .await;
                            Ok((draft, safety))
                        }
                        Err(error) => Err(error),
                    };
                    return AsyncResult::ComposeAssistAccepted {
                        pending: compose,
                        request_id: compose_assist_request_id,
                        reopen_editor: compose_assist_reopen_editor,
                        result: accepted,
                    };
                }
                let send_recovery_preview = match &result {
                    Ok(Reply::SendRecoveryPreview {
                        outcome,
                        recoverable: true,
                        evidence_sha256: Some(evidence),
                        ..
                    }) => Some((
                        outcome.account_id.clone(),
                        outcome.identity.operation_id.clone(),
                        evidence.clone(),
                    )),
                    _ => None,
                };
                let result = result.map(|reply| format_platform_response(&reply));
                AsyncResult::PlatformModalLoaded {
                    send_recovery_preview,
                    compose,
                    title,
                    result,
                }
            });
        }

        if app.diagnostics.page.refresh_pending {
            app.diagnostics.page.refresh_pending = false;
            app.diagnostics.pending_status_refresh = false;
            app.diagnostics.page.pending_requests = 6;
            app.diagnostics.request_id = app.diagnostics.request_id.wrapping_add(1);
            let request_id = app.diagnostics.request_id;
            for (kind, request) in [
                (
                    ReplaceableRequestKey::DiagnosticsStatus,
                    Command::GetStatus(ops::GetStatus),
                ),
                (
                    ReplaceableRequestKey::DiagnosticsDoctor,
                    Command::GetDoctorReport(ops::GetDoctorReport),
                ),
                (
                    ReplaceableRequestKey::DiagnosticsEvents,
                    Command::ListEvents(ops::ListEvents {
                        limit: 20,
                        level: None,
                        category: None,
                        since: None,
                        until: None,
                        search: None,
                        category_prefix: None,
                        offset: 0,
                    }),
                ),
                (
                    ReplaceableRequestKey::DiagnosticsLogs,
                    Command::GetLogs(ops::GetLogs {
                        limit: 200,
                        level: None,
                        search: None,
                    }),
                ),
                (
                    ReplaceableRequestKey::DiagnosticsJobs,
                    Command::ListJobs(ops::ListJobs),
                ),
                (
                    ReplaceableRequestKey::DiagnosticsActivity,
                    Command::ListActivity(ops::ListActivity {
                        filter: mxr_sdk::types::ActivityFilter {
                            since: Some(chrono::Utc::now().timestamp_millis() - 86_400_000),
                            ..Default::default()
                        },
                        limit: 200,
                        cursor: None,
                    }),
                ),
            ] {
                let _ = replaceable.send(ReplaceableRequest::Diagnostics {
                    kind,
                    request: Box::new(request),
                    request_id,
                    enqueued_at: Instant::now(),
                });
            }
        }

        if app.diagnostics.pending_status_refresh {
            app.diagnostics.pending_status_refresh = false;
            app.diagnostics.status_request_id = app.diagnostics.status_request_id.wrapping_add(1);
            let _ = replaceable.send(ReplaceableRequest::Status {
                request_id: app.diagnostics.status_request_id,
                enqueued_at: Instant::now(),
            });
        }

        if let Some((request, owner)) = app.diagnostics.pending_recovery_request.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = bg.for_workspace(owner.clone()).call(request.clone()).await;
                AsyncResult::Recovery {
                    owner,
                    request,
                    result: Box::new(result),
                }
            });
        }

        if app.accounts.page.refresh_pending {
            app.accounts.page.refresh_pending = false;
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let result = load_accounts_page_accounts(&bg).await;
                AsyncResult::Accounts(result)
            });
        }

        if app.mailbox.pending_labels_refresh {
            app.mailbox.pending_labels_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let (resp, all, counts) = tokio::join!(
                    ipc_call(
                        &bg,
                        ops::ListLabels {
                            account_id: None,
                            all_accounts: false,
                        },
                    ),
                    ipc_call(
                        &bg,
                        ops::ListLabels {
                            account_id: None,
                            all_accounts: true,
                        },
                    ),
                    ipc_call(&bg, ops::SystemMailboxCounts { account_id: None }),
                );
                let counts = counts.unwrap_or_default();
                let result = match resp {
                    Ok(labels) => Ok(match all {
                        Ok(all) => crate::client::sidebar_labels_across_accounts(
                            labels,
                            Some(&all),
                            &counts,
                        ),
                        _ => labels,
                    }),
                    Err(e) => Err(e),
                };
                AsyncResult::Labels(result)
            });
        }

        if app.mailbox.pending_all_envelopes_refresh {
            app.mailbox.pending_all_envelopes_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let result = ipc_call(
                    &bg,
                    ops::ListEnvelopes {
                        label_id: None,
                        account_id: None,
                        limit: 5000,
                        offset: 0,
                        label_role: crate::client::all_mail_role(),
                    },
                )
                .await;
                AsyncResult::AllEnvelopes(result)
            });
        }

        if app.mailbox.pending_subscriptions_refresh {
            app.mailbox.pending_subscriptions_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let result = ipc_call(
                    &bg,
                    ops::ListSubscriptions {
                        account_id: None,
                        limit: 500,
                        all_accounts: false,
                    },
                )
                .await;
                AsyncResult::Subscriptions(result)
            });
        }

        if let Some(query) = app.pending_expert_query.take() {
            let bg = bg.clone();
            let account_id = app.default_account_id().cloned();
            let _ = submit_task(&queued, async move {
                let Some(account_id) = account_id else {
                    return AsyncResult::Expert(Err(MxrError::Ipc("no default account".into())));
                };
                let result = ipc_call(
                    &bg,
                    ops::FindExpert {
                        account_id,
                        query,
                        include_self: false,
                        limit: 5,
                    },
                )
                .await;
                AsyncResult::Expert(result)
            });
        }

        if let Some(query) = app.pending_whois_query.take() {
            let bg = bg.clone();
            let account_id = app.default_account_id().cloned();
            let _ = submit_task(&queued, async move {
                let Some(account_id) = account_id else {
                    return AsyncResult::Whois(Err(MxrError::Ipc("no default account".into())));
                };
                let result = ipc_call(
                    &bg,
                    ops::ExplainEntity {
                        account_id,
                        query,
                        limit: 10,
                    },
                )
                .await;
                AsyncResult::Whois(result)
            });
        }

        if let Some(thread_id) = app.pending_briefing_request.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::GetThreadBriefing {
                        thread_id,
                        refresh: false,
                    },
                )
                .await;
                AsyncResult::Briefing(result)
            });
        }

        if app.mailbox.pending_snoozed_refresh {
            app.mailbox.pending_snoozed_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let snoozed = match ipc_call(&bg, ops::ListSnoozed).await {
                    Ok(snoozed) => snoozed,
                    Err(e) => return AsyncResult::Snoozed(Err(e)),
                };
                if snoozed.is_empty() {
                    return AsyncResult::Snoozed(Ok((snoozed, Vec::new())));
                }
                let message_ids = snoozed
                    .iter()
                    .map(|entry| entry.message_id.clone())
                    .collect();
                let result = ipc_call(&bg, ops::ListEnvelopesByIds { message_ids })
                    .await
                    .map(|envelopes| (snoozed, envelopes));
                AsyncResult::Snoozed(result)
            });
        }

        if app.mailbox.pending_owed_refresh {
            app.mailbox.pending_owed_refresh = false;
            let bg = bg.clone();
            let account_id = app.default_account_id().cloned();
            let _ = submit_task(&queued, async move {
                let Some(account_id) = account_id else {
                    return AsyncResult::OwedReplies(Ok((Vec::new(), None)));
                };
                let result = ipc_call(
                    &bg,
                    ops::ListOwedReplies {
                        account_id,
                        older_than_days: None,
                        within_days: None,
                        limit: 100,
                        all: false,
                    },
                )
                .await
                .map(|replies::OwedReplies { rows, people }| (rows, people));
                AsyncResult::OwedReplies(result)
            });
        }

        if app.mailbox.pending_desk_refresh {
            app.mailbox.pending_desk_refresh = false;
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let result = ipc_call(&bg, desk_request())
                    .await
                    .map(crate::app::DeskPageState::from);
                AsyncResult::Desk(result)
            });
        }

        if std::mem::take(&mut app.mailbox.focus_page.pending_refresh) {
            let owed_only = app.mailbox.focus_page.owed_only;
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                let owed = async {
                    match ipc_call(&bg, crate::app::focus_desk_request()).await {
                        Ok(replies::Desk { owed, people, .. }) => Ok((owed, people)),
                        Err(e) => Err(e),
                    }
                };
                let reply_later = async {
                    if owed_only {
                        return Ok(Vec::new());
                    }
                    ipc_call(&bg, ops::ListReplyQueue).await
                };
                let (owed, reply_later) = futures::join!(owed, reply_later);
                AsyncResult::FocusQueue { owed, reply_later }
            });
        }

        if std::mem::take(&mut app.mailbox.now_page.pending_refresh) {
            let need_guide = app.mailbox.now_page.guide.is_none();
            let now_bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                AsyncResult::Now(fetch_now(&now_bg, need_guide).await.map(Box::new))
            });
            let mark_seen = std::mem::take(&mut app.mailbox.now_page.pending_mark_seen);
            let open_since = app.mailbox.now_page.arrivals.as_ref().map(|a| a.since);
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                AsyncResult::Arrivals(
                    ipc_call(
                        &bg,
                        ops::GetArrivals {
                            account_id: None,
                            mark_seen,
                            since: open_since,
                        },
                    )
                    .await
                    .map(Box::new),
                )
            });
        }

        spawn_trust_fetches(&mut app, &bg, &result_tx);
        crate::assistant_ipc::spawn_assistant_requests(&mut app, &bg, &assistant_io);

        if std::mem::take(&mut app.mailbox.messages_page.pending_refresh) {
            let need_guide = app.mailbox.messages_page.guide.is_none();
            let bg = bg.clone();
            let filter = app.mailbox.messages_page.filter;
            spawn_interactive(&result_tx, async move {
                AsyncResult::Messages(fetch_messages(&bg, filter, need_guide).await.map(Box::new))
            });
        }

        if let Some((row_id, topic)) = app.mailbox.messages_page.pending_person.take() {
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                let resp = ipc_call(
                    &bg,
                    ops::GetPerson {
                        account_id: None,
                        person: row_id.clone(),
                        topic: topic.clone(),
                        conversation: true,
                    },
                )
                .await;
                AsyncResult::PersonPage(
                    row_id,
                    topic,
                    match resp {
                        Ok(page) => Ok(Box::new(page)),
                        Err(e) => Err(e),
                    },
                )
            });
        }

        if let Some(thread_id) = app.mailbox.messages_page.pending_ack_preview.take() {
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                let resp = ipc_call(
                    &bg,
                    ops::AckMessage {
                        thread_id,
                        dry_run: true,
                        expect_text: None,
                        preview_token: None,
                    },
                )
                .await;
                AsyncResult::MessagesAck(match resp {
                    Ok(ack) => Ok(Box::new(ack)),
                    Err(e) => Err(e),
                })
            });
        }

        spawn_reading_fetches(&mut app, &bg, &result_tx);

        if std::mem::take(&mut app.mailbox.pending_rail_refresh) {
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                let resp = ipc_call(&bg, ops::GetRail { account_id: None }).await;
                AsyncResult::Rail(resp)
            });
        }

        if std::mem::take(&mut app.mailbox.now_page.pending_digest_preview) {
            let cut = app
                .mailbox
                .now_page
                .now
                .as_ref()
                .and_then(|now| now.updates.as_ref())
                .map(|card| card.since);
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                AsyncResult::NowDigestPreview(preview_let_go(&bg, cut, None).await)
            });
        }

        if std::mem::take(&mut app.mailbox.updates_page.pending_refresh) {
            let need_guide = app.mailbox.updates_page.guide.is_none();
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                AsyncResult::Updates(fetch_updates(&bg, true, need_guide).await.map(Box::new))
            });
        }

        if std::mem::take(&mut app.mailbox.updates_page.pending_latest_code) {
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                AsyncResult::LatestCodes(
                    ipc_call(
                        &bg,
                        ops::ListOneTimeCodes {
                            account_id: None,
                            limit: Some(5),
                        },
                    )
                    .await,
                )
            });
        }

        if std::mem::take(&mut app.mailbox.updates_page.pending_let_go_preview) {
            let cut = app
                .mailbox
                .updates_page
                .digest
                .as_ref()
                .map(|digest| digest.cut.at);
            let line = app.mailbox.updates_page.let_go_line.clone();
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                AsyncResult::UpdatesLetGoPreview(
                    preview_let_go(&bg, cut, line.clone())
                        .await
                        .map(|preview| (line, preview)),
                )
            });
        }

        if std::mem::take(&mut app.mailbox.todo_page.pending_refresh) {
            let mark_seen = std::mem::take(&mut app.mailbox.todo_page.pending_mark_seen);
            let need_guide = app.mailbox.todo_page.guide.is_none();
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                AsyncResult::TodoRunway(fetch_todo_runway(&bg, mark_seen, need_guide).await)
            });
        }

        spawn_records_fetches(&mut app, &bg, &result_tx);

        if let Some(request) = app.mailbox.todo_page.pending_microsoft.take() {
            let bg = bg.clone();
            if submit_task(&queued, async move {
                AsyncResult::MicrosoftTodo(match ipc_call(&bg, request).await {
                    Ok(data) => Ok(Box::new(data)),
                    Err(error) => Err(error),
                })
            })
            .is_err()
            {
                app.mailbox.todo_page.microsoft_busy = false;
                app.status_message = Some(
                    "Could not queue the Microsoft To Do request; reopen Todos to try again."
                        .into(),
                );
            }
        }

        if let Some(list) = app.mailbox.todo_page.pending_list.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                match list {
                    crate::app::TodoListFetch::Expired => {
                        let resp = ipc_call(
                            &bg,
                            ops::ListTodos {
                                account_id: None,
                                state: mxr_sdk::types::TodoStateData::Expired,
                                limit: 200,
                            },
                        )
                        .await;
                        AsyncResult::TodoExpired(resp)
                    }
                    crate::app::TodoListFetch::Catchup => {
                        let resp = ipc_call(&bg, ops::GetTodoCatchup { account_id: None }).await;
                        AsyncResult::TodoCatchup(resp)
                    }
                }
            });
        }

        if std::mem::take(&mut app.mailbox.todo_page.pending_catchup_preview) {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let resp = ipc_call(
                    &bg,
                    ops::SetTodoCatchup {
                        account_id: None,
                        decision: mxr_sdk::types::TodoCatchupDecisionData::LetGoAll,
                        dry_run: true,
                    },
                )
                .await;
                AsyncResult::TodoCatchupPreview(resp)
            });
        }

        if let Some((todo_id, suggestion_id, _)) = app.mailbox.todo_page.pending_resolution.take() {
            let bg = bg.clone();
            let task_id = todo_id.clone();
            let source_id = suggestion_id.clone();
            let _ = submit_task(&queued, async move {
                let response = ipc_call(
                    &bg,
                    ops::ResolveTodoSuggestion {
                        todo_id,
                        suggestion_id,
                        action: mxr_sdk::types::TodoResolutionActionData::Preview,
                        dry_run: true,
                    },
                )
                .await;
                AsyncResult::TodoResolutionPreview(task_id, source_id, response)
            });
        }

        if let Some(target) = app.mailbox.pending_sweep_preview.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let resp = ipc_call(&bg, sweep_request(&target, true, None)).await;
                let result = match resp {
                    Ok(replies::PlaceSwept { preview, .. }) => {
                        Ok(crate::app::PendingSweepConfirm {
                            target,
                            preview,
                            sweep_focused: true,
                        })
                    }
                    Err(e) => Err(e),
                };
                AsyncResult::SweepPreview(result)
            });
        }

        if let Some(confirm) = app.mailbox.pending_sweep.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                AsyncResult::PlaceSwept(run_sweep(&bg, confirm).await)
            });
        }

        if app.mailbox.pending_calendar_invites_refresh {
            app.mailbox.pending_calendar_invites_refresh = false;
            let bg_invites = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg_invites,
                    ops::ListInvites {
                        account_id: None,
                        limit: 200,
                    },
                )
                .await;
                AsyncResult::CalendarInvites(result)
            });
            let bg_events = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg_events,
                    ops::ListCalendarEvents {
                        account_id: None,
                        limit: 200,
                        since_utc: None,
                    },
                )
                .await;
                AsyncResult::CalendarEvents(result)
            });
            let bg_caldav = bg.clone();
            spawn_interactive(&result_tx, async move {
                let result = ipc_call(
                    &bg_caldav,
                    ops::ListCalDavEvents {
                        start_utc: None,
                        end_utc: None,
                        limit: 200,
                    },
                )
                .await;
                AsyncResult::CalDavEvents(result)
            });
        }

        if let Some(message_id) = app.mailbox.pending_calendar_ics_export.take() {
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                let result = match ipc_call(&bg, ops::ExportCalendarIcs { message_id }).await {
                    Ok(exported) => {
                        let base = std::path::Path::new(&exported.filename)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
                            .unwrap_or("event.ics");
                        let dir = dirs::download_dir()
                            .or_else(dirs::home_dir)
                            .unwrap_or_else(|| std::path::PathBuf::from("."));
                        let target = dir.join(base);
                        match tokio::fs::write(&target, exported.ics.as_bytes()).await {
                            Ok(()) => Ok(target.display().to_string()),
                            Err(err) => Err(format!("Could not write {}: {err}", target.display())),
                        }
                    }
                    Err(err) => Err(err.to_string()),
                };
                AsyncResult::CalendarIcsExported(result)
            });
        }

        if let Some(open) = app.mailbox.todo_page.pending_open.take() {
            if let Some(envelope) = app.mailbox.envelope_cache.get(&open.message_id).cloned() {
                app.open_todo_envelope(envelope, open.link);
            } else {
                let bg = bg.clone();
                let need_body = !app.mailbox.body_cache.contains_key(&open.message_id);
                spawn_interactive(&result_tx, async move {
                    let result = fetch_envelope_and_body(&bg, open.message_id, need_body).await;
                    AsyncResult::TodoEnvelopeOpened(result, open.link)
                });
            }
        }

        if let Some(message_id) = app.mailbox.pending_invite_open.take() {
            let voice_request = app
                .compose
                .viewing_voice_source
                .then_some(app.compose.voice_source_request_id);
            if voice_request.is_none() {
                if let Some(envelope) = app.mailbox.envelope_cache.get(&message_id).cloned() {
                    app.open_invite_envelope(envelope);
                } else {
                    let bg = bg.clone();
                    let need_body = !app.mailbox.body_cache.contains_key(&message_id);
                    spawn_interactive(&result_tx, async move {
                        let result = fetch_envelope_and_body(&bg, message_id, need_body).await;
                        AsyncResult::InviteEnvelopeOpened(result)
                    });
                }
            } else if let Some(id) = voice_request {
                let bg = bg.clone();
                let need_body = !app.mailbox.body_cache.contains_key(&message_id);
                spawn_interactive(&result_tx, async move {
                    let result = fetch_envelope_and_body(&bg, message_id, need_body).await;
                    AsyncResult::VoiceSourceOpened(id, result)
                });
            }
        }

        for message_id in app.prefetch_candidates() {
            app.mailbox
                .in_flight_envelope_prefetches
                .insert(message_id.clone());
            let need_env = !app.mailbox.envelope_cache.contains_key(&message_id);
            let need_body = !app.mailbox.body_cache.contains_key(&message_id);
            let bg = bg.clone();
            let _ = submit_task(&bg_low, async move {
                let (envelope, body) = tokio::join!(
                    async {
                        if need_env {
                            ipc_call(
                                &bg,
                                ops::GetEnvelope {
                                    message_id: message_id.clone(),
                                },
                            )
                            .await
                            .ok()
                        } else {
                            None
                        }
                    },
                    async {
                        if need_body {
                            ipc_call(
                                &bg,
                                ops::GetBody {
                                    message_id: message_id.clone(),
                                },
                            )
                            .await
                            .ok()
                        } else {
                            None
                        }
                    },
                );
                AsyncResult::EmailPrefetched {
                    message_id,
                    envelope,
                    body,
                }
            });
        }

        if app.mailbox.pending_commitment_counts_refresh {
            app.mailbox.pending_commitment_counts_refresh = false;
            let bg = bg.clone();
            let envelopes = app
                .mailbox
                .all_envelopes
                .iter()
                .chain(app.mailbox.envelopes.iter())
                .chain(app.search.page.results.iter())
                .cloned()
                .collect::<Vec<_>>();
            let _ = submit_task(&bg_low, async move {
                AsyncResult::CommitmentCounts(load_open_commitment_counts(&bg, envelopes).await)
            });
        }

        if let Some(account) = app.accounts.pending_save.take() {
            let is_outlook = matches!(
                account.sync,
                Some(
                    mxr_sdk::types::AccountSyncConfigData::OutlookPersonal { .. }
                        | mxr_sdk::types::AccountSyncConfigData::OutlookWork { .. }
                )
            );
            if is_outlook {
                app.accounts.pending_auth_session_account = Some(account.clone());
                app.accounts.page.operation_in_flight = true;
                let bg2 = bg.clone();
                let result_tx2 = result_tx.clone();
                tokio::spawn(async move {
                    spawn_outlook_auth_session(&bg2, result_tx2, account, false).await;
                });
            } else {
                let bg = bg.clone();
                let _ = submit_task(&queued, async move {
                    let result = run_account_save_workflow(&bg, account).await;
                    AsyncResult::AccountOperation(result)
                });
            }
        }

        if let Some(email) = app.accounts.pending_discovery.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::DiscoverAccountSettings {
                        email: email.clone(),
                    },
                )
                .await;
                AsyncResult::AccountDiscovery { email, result }
            });
        }

        if let Some(account) = app.accounts.pending_test.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result =
                    request_account_operation(&bg, ops::TestAccountConfig { account }).await;
                AsyncResult::AccountOperation(result)
            });
        }

        if let Some((account, reauthorize)) = app.accounts.pending_authorize.take() {
            let is_outlook = matches!(
                account.sync,
                Some(
                    mxr_sdk::types::AccountSyncConfigData::OutlookPersonal { .. }
                        | mxr_sdk::types::AccountSyncConfigData::OutlookWork { .. }
                )
            );
            if is_outlook {
                app.accounts.pending_auth_session_account = Some(account.clone());
                app.accounts.page.operation_in_flight = true;
                let bg2 = bg.clone();
                let result_tx2 = result_tx.clone();
                tokio::spawn(async move {
                    spawn_outlook_auth_session(&bg2, result_tx2, account, reauthorize).await;
                });
            } else {
                let bg = bg.clone();
                let _ = submit_task(&queued, async move {
                    let result = request_account_operation(
                        &bg,
                        ops::AuthorizeAccountConfig {
                            account,
                            reauthorize,
                        },
                    )
                    .await;
                    AsyncResult::AccountOperation(result)
                });
            }
        }

        if let Some(key) = app.accounts.pending_set_default.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = request_account_operation(&bg, ops::SetDefaultAccount { key }).await;
                AsyncResult::AccountOperation(result)
            });
        }

        if let Some((key, color, tag, dry_run)) = app.accounts.pending_identity.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = request_account_operation(
                    &bg,
                    ops::SetAccountIdentity {
                        key,
                        color: Some(color),
                        tag: Some(tag),
                        dry_run,
                    },
                )
                .await;
                AsyncResult::AccountOperation(result)
            });
        }

        if app.analytics.refresh_pending {
            app.analytics.refresh_pending = false;
            app.analytics.loading = true;
            app.analytics.error = None;
            let view = app.analytics.view;
            let Some(request) = app.analytics_request_for_active_view() else {
                app.analytics.loading = false;
                app.analytics.error = Some("Cadence drift needs an enabled account.".into());
                continue;
            };
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let resp = ipc_call(&bg, request).await;
                let result: Result<crate::async_result::AnalyticsResultPayload, MxrError> =
                    match resp {
                        Ok(Reply::StorageBreakdown { rows }) => {
                            Ok(crate::async_result::AnalyticsResultPayload::Storage(rows))
                        }
                        Ok(Reply::LargestMessages { rows }) => {
                            Ok(crate::async_result::AnalyticsResultPayload::LargestMessages(rows))
                        }
                        Ok(Reply::StaleThreads { rows }) => {
                            Ok(crate::async_result::AnalyticsResultPayload::Stale(rows))
                        }
                        Ok(Reply::ContactAsymmetry { rows }) => {
                            Ok(crate::async_result::AnalyticsResultPayload::Asymmetry(rows))
                        }
                        Ok(Reply::ContactDecay { rows }) => {
                            Ok(crate::async_result::AnalyticsResultPayload::Decay(rows))
                        }
                        Ok(Reply::CadenceDriftList { rows }) => Ok(
                            crate::async_result::AnalyticsResultPayload::CadenceDrift(rows),
                        ),
                        Ok(Reply::ResponseTime { summary }) => Ok(
                            crate::async_result::AnalyticsResultPayload::ResponseTime(summary),
                        ),
                        Ok(Reply::Subscriptions { subscriptions }) => {
                            Ok(crate::async_result::AnalyticsResultPayload::Subscriptions(
                                subscriptions,
                            ))
                        }
                        Ok(Reply::SearchAggregation { groups, .. }) => Ok(
                            crate::async_result::AnalyticsResultPayload::SearchAggregation(groups),
                        ),
                        Ok(Reply::Wrapped { summary }) => Ok(
                            crate::async_result::AnalyticsResultPayload::Wrapped(Box::new(summary)),
                        ),
                        Ok(Reply::RefreshedContacts { rows }) => Ok(
                            crate::async_result::AnalyticsResultPayload::ContactsRefreshed { rows },
                        ),
                        Ok(_) => Err(MxrError::Ipc("unexpected analytics response".into())),
                        Err(e) => Err(e),
                    };
                AsyncResult::AnalyticsResult {
                    view,
                    result: Box::new(result),
                }
            });
        }

        if app.analytics.pending_contacts_refresh {
            app.analytics.pending_contacts_refresh = false;
            let view = app.analytics.view;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result: Result<crate::async_result::AnalyticsResultPayload, MxrError> =
                    ipc_call(&bg, ops::RefreshContacts).await.map(|rows| {
                        crate::async_result::AnalyticsResultPayload::ContactsRefreshed { rows }
                    });
                AsyncResult::AnalyticsResult {
                    view,
                    result: Box::new(result),
                }
            });
        }

        if let Some(account) = app.accounts.pending_repair.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result =
                    request_account_operation(&bg, ops::RepairAccountConfig { account }).await;
                AsyncResult::AccountOperation(result)
            });
        }

        if app.diagnostics.pending_bug_report {
            app.diagnostics.pending_bug_report = false;
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = ipc_call(
                    &bg,
                    ops::GenerateBugReport {
                        verbose: false,
                        full_logs: false,
                        since: None,
                    },
                )
                .await;
                AsyncResult::BugReport(result)
            });
        }

        if let Some(pending) = app.mailbox.pending_attachment_action.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let destination = match pending.operation {
                    AttachmentOperation::Open => {
                        let dir = mxr_config::data_dir().join("attachments");
                        if let Err(error) = std::fs::create_dir_all(&dir) {
                            return AsyncResult::AttachmentFile {
                                operation: pending.operation,
                                result: Err(MxrError::Ipc(error.to_string())),
                            };
                        }
                        let safe_name = std::path::Path::new(&pending.filename)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .filter(|name| !name.is_empty() && *name != "." && *name != "..")
                            .unwrap_or("attachment");
                        dir.join(format!("{}-{safe_name}", pending.attachment_id))
                    }
                    AttachmentOperation::Download => match pending.destination.clone() {
                        Some(path) => path,
                        None => {
                            return AsyncResult::AttachmentFile {
                                operation: pending.operation,
                                result: Err(MxrError::Ipc(
                                    "download destination is missing".into(),
                                )),
                            };
                        }
                    },
                };
                let response = bg
                    .download_attachment(
                        pending.message_id,
                        pending.attachment_id.clone(),
                        destination,
                        pending.operation == AttachmentOperation::Open || pending.replace_existing,
                    )
                    .await
                    .map(|file| mxr_sdk::types::AttachmentFile {
                        attachment_id: pending.attachment_id,
                        filename: file.filename,
                        path: file.path.display().to_string(),
                    })
                    .map_err(MxrError::from);
                let result = match response {
                    Ok(file) => {
                        if pending.operation == AttachmentOperation::Open {
                            open::that(&file.path).map(|()| file).map_err(|error| {
                                MxrError::Ipc(format!(
                                    "attachment downloaded but could not be opened: {error}"
                                ))
                            })
                        } else {
                            Ok(file)
                        }
                    }
                    Err(error) => Err(error),
                };
                AsyncResult::AttachmentFile {
                    operation: pending.operation,
                    result,
                }
            });
        }

        if let Some(role) = app.mailbox.pending_role_fetch.take() {
            let bg = bg.clone();
            spawn_interactive(&result_tx, async move {
                let envelopes = ipc_call(
                    &bg,
                    ops::ListEnvelopes {
                        label_id: None,
                        account_id: None,
                        limit: 5000,
                        offset: 0,
                        label_role: role.system_mailbox_wire_name().map(str::to_string),
                    },
                )
                .await;
                AsyncResult::LabelEnvelopes(envelopes)
            });
        }

        if let Some(label_id) = app.mailbox.pending_label_fetch.take() {
            let bg = bg.clone();
            let label_role = crate::client::unified_role_for(&app.mailbox.labels, &label_id);
            spawn_interactive(&result_tx, async move {
                let envelopes = ipc_call(
                    &bg,
                    ops::ListEnvelopes {
                        label_id: Some(label_id),
                        account_id: None,
                        limit: 5000,
                        offset: 0,
                        label_role,
                    },
                )
                .await;
                AsyncResult::LabelEnvelopes(envelopes)
            });
        }

        let now = std::time::Instant::now();
        let mut deferred_mutations = Vec::new();
        app.run_undo_when_settled();
        for queued_mutation in app.pending_mutation_queue.drain(..) {
            if !queued_mutation.ready_to_run(now) {
                deferred_mutations.push(queued_mutation);
                continue;
            }
            let app::QueuedMutation {
                expected_workspace,
                id: mutation_id,
                request: req,
                effect,
                best_effort,
                attempts,
                run_after: _,
            } = queued_mutation;
            let queued_change = mutation_id;
            let retry = (attempts < app::TRANSIENT_MUTATION_MAX_RETRIES
                && mutation_can_auto_retry(&req))
            .then(|| app::QueuedMutation {
                expected_workspace: expected_workspace.clone(),
                id: mutation_id,
                request: req.clone(),
                effect: effect.clone(),
                best_effort,
                attempts,
                run_after: None,
            });
            let bg = bg.clone();
            let result_tx_inner = result_tx.clone();
            let compose_file = app
                .compose
                .pending_send_mutations
                .get(&mutation_id)
                .map(|(pending, _)| pending.draft_path.clone());
            let _ = submit_task(&queued, async move {
                crate::ipc::COMMAND_OWNER.scope(expected_workspace, async move {
                let is_sync_all_request = matches!(&req, Command::SyncAll(ops::SyncAll));
                let mut sync_batch_received = false;
                let verb = mutation_verb_past(&req);
                let move_not_sure = matches!(
                    &req,
                    Command::MoveMessage(ops::MoveMessage { source: Some(source), .. }) if source == "not_sure"
                );
                let undo_id = match &req {
                    Command::UndoMutation(ops::UndoMutation { mutation_id }) => Some(mutation_id.clone()),
                    _ => None,
                };
                let resp = async {
                    let mut req = req;
                    if let Command::SendDraft(ops::SendDraft {
                        draft,
                        send_identity: Some(identity),
                        ..
                    }) = &mut req
                    {
                        let (reviewed_draft, reviewed) =
                            crate::send_recovery::prepare_reviewed_send(
                                &bg,
                                draft.clone(),
                                identity.clone(),
                            )
                            .await?;
                        *draft = reviewed_draft;
                        *identity = reviewed;
                        #[cfg(not(test))]
                        {
                            let retained = match compose_file.as_deref() {
                                Some(file) => crate::send_recovery_state::retain_reviewed_compose(
                                    &draft.account_id,
                                    &draft.id,
                                    identity,
                                    file,
                                ),
                                None => crate::send_recovery_state::retain_reviewed(
                                    &draft.account_id,
                                    &draft.id,
                                    identity,
                                ),
                            };
                            retained.map_err(|error| {
                                MxrError::Ipc(format!(
                                    "Cannot retain reviewed send identity: {error}"
                                ))
                            })?;
                        }
                        {
                            let _ = result_tx_inner.send(AsyncResult::SendIdentityRetained(
                                draft.account_id.clone(),
                                identity.clone(),
                            ));
                        }
                    }
                    if let (Some(file), Command::SaveDraftToServer(ops::SaveDraftToServer { draft })) =
                        (compose_file.as_ref(), &mut req)
                    {
                        let (canonical, identity) =
                            crate::compose_persistence::prepare_reviewed_compose(
                                &bg,
                                draft.clone(),
                                file,
                            )
                            .await?;
                        *draft = canonical;
                        let _ = result_tx_inner.send(AsyncResult::SendIdentityRetained(
                            draft.account_id.clone(),
                            identity,
                        ));
                    }
                    if is_sync_all_request {
                        let protocol_version = ipc_call(&bg, ops::GetStatus).await?.protocol_version;
                        require_sync_all_protocol(protocol_version)?;
                    }
                    Ok::<_, MxrError>(ipc_try(&bg, req).await)
                }
                .await;
                let capture_undo = |undo| {
                    let _ = result_tx_inner.send(AsyncResult::UndoCaptured(queued_change, undo));
                };
                let outcome = match resp {
                    Ok(Ok(reply)) => match reply {
                    Reply::Ack | Reply::Draft { .. } if !is_sync_all_request => Ok(effect),
                    Reply::SendReceipt {
                                local_message_id, ..
                            } => Ok({
                        let mut effect = effect;
                        if let app::MutationEffect::SentSuccess {
                            sent_message_id, ..
                        } = &mut effect
                        {
                            *sent_message_id = Some(local_message_id);
                        }
                        effect
                    }),
                    Reply::SendOutcome {
                                outcome: Some(outcome),
                            } if outcome.state == mxr_core::SendOutcomeState::Accepted
                        && matches!(effect, app::MutationEffect::SentSuccess { .. }) =>
                    {
                        Ok(effect)
                    }
                    Reply::SendOutcome { outcome } => Ok(app::MutationEffect::StatusOnly(match outcome {
                        Some(outcome) => format!(
                            "Send {}: {}",
                            outcome.identity.operation_id,
                            match outcome.state {
                                mxr_core::SendOutcomeState::Waiting => "waiting for provider; retry is automatic",
                                mxr_core::SendOutcomeState::Accepted => "provider accepted",
                                mxr_core::SendOutcomeState::Unknown =>
                                    "acceptance uncertain; do not resend",
                                mxr_core::SendOutcomeState::NotAccepted =>
                                    "not accepted; review before a new attempt",
                            }
                        ),
                        None => "No send outcome recorded".into(),
                    })),
                    Reply::MutationResult { result } if result.succeeded > 0 => {
                        if let Some(daemon_mutation_id) = result.mutation_id.clone() {
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::Mutations(vec![daemon_mutation_id]),
                                    verb_past: verb.into(),
                                    count: result.succeeded,
                                    applied_at: std::time::Instant::now(),
                                });
                        }
                        Ok(effect)
                    }
                    Reply::MutationResult { result } => Err(MxrError::Ipc(format_mutation_failure(&result))),
                    Reply::InviteResponseSent { .. } => Ok(effect),
                    Reply::SyncBatch { results } => {
                        sync_batch_received = true;
                        let _ = result_tx_inner.send(AsyncResult::SyncBatch(results.clone()));
                        if results.is_empty() {
                            Ok(app::MutationEffect::StatusOnly(
                                "No enabled sync-capable accounts".into(),
                            ))
                        } else {
                            let failures = results
                                .iter()
                                .filter(|result| {
                                    result.result == mxr_sdk::types::SyncAccountResultKind::Failed
                                })
                                .map(|result| {
                                    format!(
                                        "{}: {}",
                                        result.account_name,
                                        result.error.as_deref().unwrap_or("sync couldn't start")
                                    )
                                })
                                .collect::<Vec<_>>();
                            if failures.is_empty() {
                                Ok(effect)
                            } else {
                                Err(MxrError::Ipc(format!(
                                    "Some accounts couldn't sync: {}",
                                    failures.join("; ")
                                )))
                            }
                        }
                    }
                    Reply::ModeGuides { .. } => Ok(effect),
                    Reply::HintSeen { newly_seen, .. } => Ok(match effect {
                        app::MutationEffect::NextTime(_) if !newly_seen => {
                            app::MutationEffect::StatusOnly(String::new())
                        }
                        effect => effect,
                    }),
                    Reply::ReadingLater { copy, .. } => Ok(app::MutationEffect::ModeDone(copy)),
                    Reply::ReadingEngagement { .. }
                            | Reply::ReadingSource { .. }
                            | Reply::ReadingHighlight { .. } => Ok(effect),
                    Reply::ReadingHighlightChanged { change } if !change.dry_run => {
                        let removed = change.action == "remove";
                        let mut copy = if removed {
                            "Highlight removed".to_string()
                        } else {
                            "Note saved".to_string()
                        };
                        if let Some(daemon_mutation_id) = change.mutation_id {
                            copy.push_str(". u to undo");
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::Mutations(vec![daemon_mutation_id]),
                                    verb_past: if removed { "Removed" } else { "Edited" }.into(),
                                    count: 1,
                                    applied_at: std::time::Instant::now(),
                                });
                        } else if change.undo_unavailable {
                            copy.push_str(". Its undo couldn't be saved");
                        }
                        Ok(app::MutationEffect::ModeDone(copy))
                    }
                    Reply::MarginaliaSend { send } => Ok(app::MutationEffect::ModeDone(
                        match send.marginalia.as_ref().map(|m| open::that(&m.read_url)) {
                            Some(Ok(())) => format!("{} Opened in your browser.", send.copy),
                            Some(Err(_)) => format!(
                                "{} Open it at {}",
                                send.copy,
                                send.marginalia.map(|m| m.read_url).unwrap_or_default()
                            ),
                            None => send.copy,
                        },
                    )),
                    Reply::UnsubscribePurgeResult { result } => match result.error {
                        Some(error) => Err(MxrError::Ipc(error)),
                        None => Ok(effect),
                    },
                    Reply::MessagesAck { .. } => Ok(effect),
                    Reply::RecordChange { change } => {
                        if let Some(undo) = records_undo(&change) {
                            capture_undo(undo);
                        }
                        Ok(app::MutationEffect::Records(change.message))
                    }
                    Reply::TodoChange { change } => {
                        let (effect, scheduled) = todo_schedule_outcome(effect, &change);
                        if let Some(undo) = scheduled.or_else(|| todo_undo(&change)) {
                            capture_undo(undo);
                        }
                        if change.changed.is_empty() {
                            Ok(app::MutationEffect::Todo(change.summary))
                        } else {
                            Ok(effect)
                        }
                    }
                    Reply::SenderKindSet {
                                account_id,
                                sender_email,
                                previous,
                                ..
                            } => {
                        if matches!(effect, app::MutationEffect::SenderMoved(_)) {
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::SenderKind {
                                        account_id,
                                        sender_email,
                                        previous,
                                    },
                                    verb_past: "Moved sender".into(),
                                    count: 1,
                                    applied_at: std::time::Instant::now(),
                                });
                        }
                        Ok(effect)
                    }
                    Reply::DeskThreadsDismissed { .. }
                            | Reply::DeskThreadsRestored { .. } => Ok(effect),
                    Reply::MessagesPinned { changed, .. } => match effect {
                        app::MutationEffect::UpdatesPin {
                            message_id,
                            prior_pinned,
                            status,
                        } => {
                            let (effect, undo) =
                                updates_pin_outcome(message_id, prior_pinned, status, changed);
                            if let Some(undo) = undo {
                                capture_undo(undo);
                            }
                            Ok(effect)
                        }
                        effect => Ok(effect),
                    },
                    Reply::MessageMoved { outcome } => {
                        if let Some(correction_id) = outcome.correction_id {
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::Move(correction_id),
                                    verb_past: "Moved".into(),
                                    count: 1,
                                    applied_at: std::time::Instant::now(),
                                });
                        }
                        let status = app::move_status(&outcome, move_not_sure);
                        let _ = result_tx_inner
                            .send(AsyncResult::Moved(Box::new(outcome), move_not_sure));
                        Ok(app::MutationEffect::ModeDone(status))
                    }
                    Reply::MoveUndone { copy, .. } => Ok(app::MutationEffect::ModeDone(copy)),
                    Reply::ModeDone {
                                items,
                                mutation_id,
                                undo_unavailable,
                                dry_run: false,
                            } => {
                        let (effect, undo) =
                            mode_done_outcome(&items, mutation_id, undo_unavailable);
                        if let Some(undo) = undo {
                            capture_undo(undo);
                        }
                        effect
                    }
                    Reply::UpdatesLetGo { result } if !result.dry_run => {
                        let (effect, undo) = updates_let_go_outcome(&result);
                        if let Some(undo) = undo {
                            capture_undo(undo);
                        }
                        effect
                    }
                    Reply::UpdateSource { change } => {
                        let undoing = matches!(
                            &effect,
                            app::MutationEffect::ModeDone(message) if !message.is_empty()
                        );
                        if !undoing {
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::UpdateSource {
                                        account_id: change.account_id.clone(),
                                        source_key: change.source_key.clone(),
                                        prior: change.prior,
                                    },
                                    verb_past: "Tuned".into(),
                                    count: 1,
                                    applied_at: std::time::Instant::now(),
                                });
                        }
                        let copy = crate::ui::sanitize::one_line(&change.copy);
                        Ok(app::MutationEffect::ModeDone(if undoing {
                            copy
                        } else {
                            format!("{copy} u to undo")
                        }))
                    }
                    Reply::DeskItemsResolved {
                                items,
                                mutation_id,
                                undo_unavailable,
                                ..
                            } => {
                        let done = items.iter().filter(|item| item.error.is_none()).count();
                        let effect = if mutation_id.is_some() {
                            effect
                        } else if undo_unavailable {
                            app::MutationEffect::RefreshPlaces(
                                "Done, but its undo couldn't be saved".into(),
                            )
                        } else {
                            app::MutationEffect::RefreshPlaces("Done".into())
                        };
                        if let Some(daemon_mutation_id) = mutation_id {
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::Mutations(vec![daemon_mutation_id]),
                                    verb_past: "Done".into(),
                                    count: done as u32,
                                    applied_at: std::time::Instant::now(),
                                });
                        }
                        match items.iter().find_map(|item| item.error.as_deref()) {
                            None => Ok(effect),
                            Some(error) => Err(MxrError::Ipc(format!("Not done: {error}"))),
                        }
                    }
                    Reply::ThreadsDeferred {
                                items,
                                until,
                                mutation_id,
                                ..
                            } => {
                        let when = until
                            .with_timezone(&chrono::Local)
                            .format("%a %e %b %H:%M")
                            .to_string();
                        let set = items
                            .iter()
                            .filter(|item| item.error.is_none())
                            .filter_map(|item| item.kind)
                            .collect::<Vec<_>>();
                        let status = match set.first() {
                            Some(mxr_sdk::types::DeferKindData::Waiting) => {
                                format!("Back {when} if nobody replies")
                            }
                            _ => format!("Reply later: back {when}"),
                        };
                        if let Some(daemon_mutation_id) = mutation_id {
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::Mutations(vec![daemon_mutation_id]),
                                    verb_past: "Time set".into(),
                                    count: set.len() as u32,
                                    applied_at: std::time::Instant::now(),
                                });
                        }
                        match items.iter().find_map(|item| item.error.as_deref()) {
                            None => Ok(app::MutationEffect::RefreshPlaces(format!(
                                "{status}. Press u to undo"
                            ))),
                            Some(error) => Err(MxrError::Ipc(format!("Not set: {error}"))),
                        }
                    }
                    _ => Err(MxrError::Ipc("unexpected response to mutation".into())),
                    },
                    Ok(Err(Error::Daemon {
                        message,
                        details,
                        code,
                        ..
                    })) => {
                        if code == "archive_incomplete" {
                            if let Some(undo) = archive_partial_undo(details, verb) {
                                capture_undo(undo);
                            }
                        }
                        if let (Some(mutation_id), Some(failed)) =
                            (undo_id, undo_retry_count(&message))
                        {
                            capture_undo(app::PendingUndo {
                                    action: app::UndoAction::Mutations(vec![mutation_id]),
                                    verb_past: "Not yet restored:".into(),
                                    count: failed,
                                    applied_at: std::time::Instant::now(),
                                });
                        }
                        Err(MxrError::Ipc(message))
                    }
                    Ok(Err(error)) => Err(error.into()),
                    Err(error) => Err(error),
                };
                AsyncResult::MutationResult {
                    id: mutation_id,
                    best_effort,
                    retry: retry.map(Box::new),
                    sync_request_pending_failure: is_sync_all_request && !sync_batch_received,
                    outcome: Box::new(outcome),
                }
                }).await
            });
        }
        app.pending_mutation_queue.extend(deferred_mutations);

        if let Some(pending) = app.mailbox.pending_export.take() {
            let bg = bg.clone();
            let _ = submit_task(&local_io, async move {
                AsyncResult::ExportResult(crate::export_output::export_thread(&bg, pending).await)
            });
        }

        if let Some(compose_action) = app.compose.pending_compose.take() {
            let bg = bg.clone();
            let _ = submit_task(&queued, async move {
                let result = handle_compose_action(&bg, compose_action).await;
                AsyncResult::ComposeReady(result)
            });
        }

        if app.has_remote_capability(mxr_core::RemoteCapability::MailSend) {
            if let Some(env_id) = app.context_envelope().map(|env| env.id.clone()) {
                let already_warming = app
                    .compose
                    .last_prewarmed_message_id
                    .as_ref()
                    .is_some_and(|id| id == &env_id);
                let already_cached = app.compose.reply_context_cache.contains_key(&env_id);
                if !already_warming && !already_cached {
                    app.compose.last_prewarmed_message_id = Some(env_id.clone());
                    let bg = bg.clone();
                    let result_tx_clone = result_tx.clone();
                    let message_id = env_id.clone();
                    let generation = app.compose.reply_context_generation;
                    tokio::spawn(async move {
                        let reply =
                            fetch_reply_context_dedicated(&bg, message_id.clone(), false).await;
                        let reply_all =
                            fetch_reply_context_dedicated(&bg, message_id.clone(), true).await;
                        let _ = result_tx_clone.send(AsyncResult::ReplyContextWarmed {
                            message_id,
                            generation,
                            reply: Box::new(reply),
                            reply_all: Box::new(reply_all),
                        });
                    });
                }
            }
        }

        // Future that resolves when the debounced summary request is
        // ready to fire. Returns `pending` (never resolves) when no
        // debounce is set, so the select arm stays armed without
        // forcing a wake-up. Re-evaluated each loop iteration, so a
        // freshly-stamped debounce shifts the deadline correctly.
        let debounce_wait = async {
            match app.pending_summary_debounce.as_ref() {
                Some((_, deadline)) => tokio::time::sleep_until(*deadline).await,
                None => std::future::pending::<()>().await,
            }
        };

        tokio::select! {
            event = events.as_mut().expect("event stream").next() => {
                if let Some(Ok(Event::Key(key))) = event {
                    if let Some(action) = app.handle_key(key) {
                        if matches!(action, crate::action::Action::CancelOutlookAuth) {
                            if let Some(session) =
                                app.accounts.page.active_auth_session.take()
                            {
                                app.accounts.pending_auth_session_account = None;
                                app.accounts.page.operation_in_flight = false;
                                app.accounts.page.throbber = Default::default();
                                let bg2 = bg.clone();
                                tokio::spawn(async move {
                                    let _ = ipc_call(
                                        &bg2,
                                        ops::CancelAuthSession {
                                            session_id: session.session_id,
                                        },
                                    )
                                    .await;
                                });
                            }
                        } else {
                            app.apply(action);
                        }
                    }
                }
                if let Some(Ok(Event::Paste(text))) = event {
                    app.handle_paste(&text);
                }
            }
            _ = debounce_wait => {
            }
            result = result_rx.recv() => {
                if let Some(msg) = result {
                    match msg {
                        AsyncResult::Search {
                            target,
                            append,
                            session_id,
                            result: Ok(results),
                        } => match target {
                            app::SearchTarget::SearchPage => {
                                if session_id != app.search.page.session_id {
                                    continue;
                                }
                                app.apply_search_page_results(append, results);
                            }
                            app::SearchTarget::Mailbox => {
                                if session_id != app.search.mailbox_session_id {
                                    continue;
                                }
                                let mut envelopes = results.envelopes;
                                app.pending_optimistic.apply(&mut envelopes);
                                app.mailbox.envelopes = envelopes;
                                app.mailbox.selected_index = 0;
                                app.mailbox.scroll_offset = 0;
                                app.mailbox.pending_commitment_counts_refresh = true;
                            }
                        },
                        AsyncResult::Search {
                            target,
                            append: _,
                            session_id,
                            result: Err(error),
                        } => {
                            match target {
                                app::SearchTarget::SearchPage => {
                                    if session_id != app.search.page.session_id {
                                        continue;
                                    }
                                    app.search.page.loading_more = false;
                                    app.search.page.load_to_end = false;
                                    app.search.page.count_pending = false;
                                    app.search.page.total_count = None;
                                    app.search.page.ui_status = app::SearchUiStatus::Error;
                                }
                                app::SearchTarget::Mailbox => {
                                    if session_id != app.search.mailbox_session_id {
                                        continue;
                                    }
                                    app.mailbox.envelopes = app.mailbox.all_envelopes.clone();
                                }
                            }
                            app.status_message = Some(format!("Search failed: {error}"));
                        }
                        AsyncResult::SearchCount {
                            session_id,
                            result: Ok(count),
                        } => {
                            if session_id != app.search.page.session_id {
                                continue;
                            }
                            app.search.page.total_count = Some(count);
                            app.search.page.count_pending = false;
                            if app.search.page.ui_status != app::SearchUiStatus::Error {
                                app.search.page.ui_status = app::SearchUiStatus::Loaded;
                            }
                        }
                        AsyncResult::SearchCount {
                            session_id,
                            result: Err(error),
                        } => {
                            if session_id != app.search.page.session_id {
                                continue;
                            }
                            app.search.page.count_pending = false;
                            if app.search.page.results.is_empty()
                                && matches!(app.search.page.ui_status, app::SearchUiStatus::Searching)
                            {
                                app.search.page.ui_status = app::SearchUiStatus::Error;
                            }
                            app.status_message = Some(format!("Search count failed: {error}"));
                        }
                        AsyncResult::ScheduledIdentityRetained(account, identity, draft_id) => {
                            let alias = format!("draft:{draft_id}");
                            app.apply_retained_send_identity(account.clone(),identity.clone());
                            if app.compose.last_send_identity.as_ref()==Some(&(account,identity)) { app.compose.last_send_query=Some(alias); }
                        }
                        AsyncResult::SendIdentityRetained(account, identity) => {
                            app.apply_retained_send_identity(account, identity);
                        }
                        AsyncResult::Rules(Ok(rules)) => {
                            app.replace_rule_list(rules);
                        }
                        AsyncResult::Rules(Err(e)) => {
                            app.rules.page.status = Some(format!("Rules error: {e}"));
                        }
                        AsyncResult::PersonalCategory {
                            generation,
                            report_if_stale,
                            view_category_id,
                            result,
                        } => {
                            app.handle_personal_category_result(
                                generation,
                                report_if_stale,
                                view_category_id,
                                result,
                            );
                        }
                        AsyncResult::SnippetsList(Ok(snippets)) => {
                            let count = snippets.len();
                            app.modals.snippets.set_snippets(snippets);
                            app.status_message = Some(if count == 0 {
                                "No snippets yet — see `mxr snippets set` to create one".into()
                            } else {
                                format!("{count} snippet(s)")
                            });
                        }
                        AsyncResult::SnippetsList(Err(e)) => {
                            app.modals.snippets.set_error(e.to_string());
                            app.status_message = Some(format!("Snippets load failed: {e}"));
                        }
                        AsyncResult::ReplyQueueList(Ok(messages)) => {
                            let count = messages.len();
                            app.mailbox.reply_later_message_ids =
                                messages.iter().map(|message| message.id.clone()).collect();
                            app.modals.reply_queue.set_messages(messages);
                            app.status_message = Some(if count == 0 {
                                "Reply queue is empty".into()
                            } else {
                                format!("{count} message(s) flagged for reply later")
                            });
                        }
                        AsyncResult::ReplyQueueList(Err(e)) => {
                            app.modals.reply_queue.set_error(e.to_string());
                            app.status_message = Some(format!("Reply queue load failed: {e}"));
                        }
                        AsyncResult::StoredDraftsLoaded(Ok((drafts, sends))) => {
                            let count = drafts.len();
                            app.modals.drafts.set_drafts(drafts);
                            app.modals.drafts.scheduled = sends
                                .into_iter()
                                .map(|send| (send.draft_id, send.send_at))
                                .collect();
                            let scheduled = app.modals.drafts.scheduled.len();
                            app.status_message = Some(match (count, scheduled) {
                                (0, _) => "No saved drafts".into(),
                                (count, 0) => format!("{count} draft(s)"),
                                (count, scheduled) => {
                                    format!("{count} draft(s), {scheduled} scheduled")
                                }
                            });
                        }
                        AsyncResult::StoredDraftUnscheduled {
                            draft_id,
                            result: Ok(()),
                        } => {
                            app.modals.drafts.finish_operation();
                            app.modals.drafts.scheduled.remove(&draft_id);
                            app.status_message =
                                Some("Scheduled send cancelled; the draft is kept".into());
                            app.push_toast(crate::app::Toast::success("Scheduled send cancelled"));
                        }
                        AsyncResult::StoredDraftUnscheduled { result: Err(e), .. } => {
                            app.modals.drafts.finish_operation();
                            app.status_message = Some(format!("Couldn't cancel the send: {e}"));
                            app.push_toast(crate::app::Toast::error(format!(
                                "Couldn't cancel the send: {e}"
                            )));
                        }
                        AsyncResult::StoredDraftsLoaded(Err(e)) => {
                            app.modals.drafts.set_error(e.to_string());
                            app.status_message = Some(format!("Drafts load failed: {e}"));
                        }
                        AsyncResult::StoredDraftDeleted { draft_id, result: Ok(()) } => {
                            app.modals.drafts.finish_operation();
                            app.modals.drafts.remove(&draft_id);
                            app.status_message = Some(format!("Deleted local draft {draft_id}"));
                            app.push_toast(crate::app::Toast::success("Draft deleted"));
                        }
                        AsyncResult::StoredDraftDeleted { result: Err(e), .. } => {
                            app.modals.drafts.finish_operation();
                            app.status_message = Some(format!("Draft delete failed: {e}"));
                            app.push_toast(crate::app::Toast::error(format!(
                                "Draft delete failed: {e}"
                            )));
                        }
                        AsyncResult::StoredDraftPushed {
                            draft_id,
                            provider,
                            result: Ok(()),
                        } => {
                            app.modals.drafts.finish_operation();
                            app.status_message = Some(format!(
                                "Copied draft {draft_id} to {provider}; local draft preserved"
                            ));
                            app.push_toast(crate::app::Toast::success(format!(
                                "Draft copied to {provider}"
                            )));
                        }
                        AsyncResult::StoredDraftPushed { result: Err(e), .. } => {
                            app.modals.drafts.finish_operation();
                            app.status_message = Some(format!("Provider draft copy failed: {e}"));
                            app.push_toast(crate::app::Toast::error(format!(
                                "Provider draft copy failed: {e}"
                            )));
                        }
                        AsyncResult::DeliveryChanged { change, changed, result } => {
                            app.delivery_changed(change, changed, result);
                        }
                        AsyncResult::DeliveriesList(Ok(rows)) => {
                            let count = rows.len();
                            app.deliveries.set_rows(rows);
                            app.status_message = Some(if count == 0 {
                                "No deliveries".into()
                            } else {
                                format!("{count} deliver{} tracked", if count == 1 { "y" } else { "ies" })
                            });
                        }
                        AsyncResult::DeliveriesList(Err(e)) => {
                            app.deliveries.set_error(e.to_string());
                            app.status_message = Some(format!("Deliveries load failed: {e}"));
                        }
                        AsyncResult::DeliveryThreadOpened(Ok(messages)) => {
                            app.open_delivery_thread(messages);
                        }
                        AsyncResult::DeliveryThreadOpened(Err(e)) => {
                            app.status_message = Some(format!("Open source email failed: {e}"));
                        }
                        AsyncResult::AssistantThreadOpened(Ok(messages)) => {
                            app.open_assistant_thread(messages);
                        }
                        AsyncResult::AssistantThreadOpened(Err(e)) => {
                            app.status_message = Some(format!("Couldn't open that email: {e}"));
                        }
                        AsyncResult::ActivityList(Ok(entries)) => {
                            let count = entries.len();
                            app.modals.activity.set_entries(entries);
                            app.status_message = Some(if count == 0 {
                                "Activity log is empty for the last 24h".into()
                            } else {
                                format!("Loaded {count} activity rows (last 24h)")
                            });
                        }
                        AsyncResult::ActivityList(Err(e)) => {
                            app.modals.activity.set_error(e.to_string());
                            app.status_message = Some(format!("Activity load failed: {e}"));
                        }
                        AsyncResult::ActivityPauseToggled(Ok(now_paused)) => {
                            app.modals.activity.paused = now_paused;
                            app.status_message = Some(if now_paused {
                                "Activity recording paused".into()
                            } else {
                                "Activity recording resumed".into()
                            });
                            app.pending_activity_refresh = true;
                        }
                        AsyncResult::ActivityPauseToggled(Err(e)) => {
                            app.status_message = Some(format!("Pause toggle failed: {e}"));
                        }
                        AsyncResult::ScreenerQueueLoaded { account_id, result } => {
                            let still_relevant = app
                                .modals
                                .screener
                                .account_id
                                .as_ref()
                                .is_some_and(|current| current == &account_id);
                            if !still_relevant {
                                continue;
                            }
                            match result {
                                Ok(entries) => {
                                    let count = entries.len();
                                    app.modals.screener.set_entries(entries);
                                    app.status_message = Some(format!(
                                        "Screener queue: {count} sender(s)",
                                    ));
                                }
                                Err(e) => {
                                    app.modals.screener.set_error(e.to_string());
                                    app.status_message =
                                        Some(format!("Screener load failed: {e}"));
                                }
                            }
                        }
                        AsyncResult::ScreenerDecisionApplied {
                            account_id,
                            sender_email,
                            result,
                        } => {
                            if let Err(e) = result {
                                app.status_message = Some(format!(
                                    "Screener disposition for {sender_email} failed: {e}"
                                ));
                                app.pending_screener_refresh = Some(account_id);
                            }
                        }
                        AsyncResult::SenderProfileLoaded { email, result } => {
                            let still_relevant = app
                                .modals
                                .sender_profile
                                .email
                                .as_deref()
                                .is_some_and(|current| current == email);
                            if !still_relevant {
                                continue;
                            }
                            match *result {
                                Ok(profile) => {
                                    app.modals.sender_profile.set_profile(profile);
                                }
                                Err(e) => {
                                    app.modals.sender_profile.set_error(e.to_string());
                                    app.status_message =
                                        Some(format!("Sender profile failed: {e}"));
                                }
                            }
                        }
                        AsyncResult::ThreadSummaryLoaded { thread_id, result } => {
                            apply_thread_summary_loaded(&mut app, thread_id, result);
                        }
                        AsyncResult::ThreadContextLoaded { thread_id, result } => {
                            apply_thread_context_loaded(&mut app, &thread_id, result);
                        }
                        AsyncResult::PromisesDetected { message_id, result } => {
                            match result {
                                Ok(detection) => app.offer_promises(message_id, *detection),
                                Err(error) => {
                                    tracing::debug!(%error, "promise check after send failed");
                                }
                            }
                        }
                        AsyncResult::ThreadGistLoaded { thread_id, result } => {
                            apply_thread_gist_loaded(&mut app, &thread_id, result);
                        }
                        AsyncResult::RowGistsLoaded {
                            thread_ids,
                            epoch,
                            result,
                        } => match result {
                            Ok(batch) => app.row_gists.apply_batch(
                                &thread_ids,
                                epoch,
                                &batch,
                                std::time::Instant::now(),
                            ),
                            Err(error) => {
                                tracing::debug!(%error, "row gists request failed");
                                app.row_gists.request_failed(&thread_ids);
                            }
                        },
                        AsyncResult::RuleDetail {
                            request_id,
                            result: Ok(rule),
                        } => {
                            if request_id != app.rules.detail_request_id {
                                tracing::trace!(request_id, current_id = app.rules.detail_request_id, "tui stale rule detail dropped");
                                continue;
                            }
                            app.rules.page.detail = Some(rule);
                            app.rules.page.panel = app::RulesPanel::Details;
                        }
                        AsyncResult::RuleDetail {
                            request_id,
                            result: Err(e),
                        } => {
                            if request_id != app.rules.detail_request_id {
                                tracing::trace!(request_id, current_id = app.rules.detail_request_id, "tui stale rule detail dropped");
                                continue;
                            }
                            app.rules.page.status = Some(format!("Rule error: {e}"));
                        }
                        AsyncResult::RuleHistory {
                            request_id,
                            result: Ok(entries),
                        } => {
                            if request_id != app.rules.history_request_id {
                                tracing::trace!(request_id, current_id = app.rules.history_request_id, "tui stale rule history dropped");
                                continue;
                            }
                            app.rules.page.history = entries;
                        }
                        AsyncResult::RuleHistory {
                            request_id,
                            result: Err(e),
                        } => {
                            if request_id != app.rules.history_request_id {
                                tracing::trace!(request_id, current_id = app.rules.history_request_id, "tui stale rule history dropped");
                                continue;
                            }
                            app.rules.page.status = Some(format!("History error: {e}"));
                        }
                        AsyncResult::RuleDryRun { request_id, result: Ok(results) } => {
                            if request_id != app.rules.dry_run_request_id { continue; }
                            app.rules.page.dry_run = results;
                            app.rules.page.dry_run_page = 0;
                        }
                        AsyncResult::RuleDryRun { request_id, result: Err(e) } => {
                            if request_id != app.rules.dry_run_request_id { continue; }
                            app.rules.page.status = Some(format!("Dry-run error: {e}"));
                        }
                        AsyncResult::RuleTreatment(result) => {
                            app.rules.page.status = Some(match result {
                                Ok(value) if value["category"] == true => "Category preview applied; manual choices preserved".into(),
                                Ok(_) => "Sorting preview applied; personal corrections preserved".into(),
                                Err(e) => format!("Sorting failed: {e}"),
                            });
                            app.rules.page.refresh_pending = true;
                        }
                        AsyncResult::RuleForm {
                            request_id,
                            result: Ok(form),
                        } => {
                            if request_id != app.rules.form_request_id {
                                tracing::trace!(request_id, current_id = app.rules.form_request_id, "tui stale rule form dropped");
                                continue;
                            }
                            app.rules.page.form.visible = true;
                            app.rules.page.form.existing_rule = form.id;
                            app.rules.page.form.account_id = form.account_id;
                            app.rules.page.form.name = form.name;
                            app.rules.page.form.condition = form.condition;
                            app.rules.page.form.action = form.action;
                            app.rules.page.form.priority = form.priority.to_string();
                            app.rules.page.form.enabled = form.enabled;
                            app.rules.page.form.active_field = 0;
                            app.sync_rule_form_editors();
                            app.rules.page.panel = app::RulesPanel::Form;
                        }
                        AsyncResult::RuleForm {
                            request_id,
                            result: Err(e),
                        } => {
                            if request_id != app.rules.form_request_id {
                                tracing::trace!(request_id, current_id = app.rules.form_request_id, "tui stale rule form dropped");
                                continue;
                            }
                            app.rules.page.status = Some(format!("Form error: {e}"));
                        }
                        AsyncResult::RuleDeleted(Ok(())) => {
                            app.rules.page.status = Some("Rule deleted".into());
                            app.rules.page.refresh_pending = true;
                        }
                        AsyncResult::RuleDeleted(Err(e)) => {
                            app.rules.page.status = Some(format!("Delete error: {e}"));
                        }
                        AsyncResult::RuleUpsert(Ok(rule)) => {
                            app.rules.page.detail = Some(rule.clone());
                            app.rules.page.form.visible = false;
                            app.rules.page.panel = app::RulesPanel::Details;
                            app.rules.page.status = Some("Rule saved".into());
                            app.rules.page.refresh_pending = true;
                        }
                        AsyncResult::RuleUpsert(Err(e)) => {
                            app.rules.page.status = Some(format!("Save error: {e}"));
                        }
                        AsyncResult::Diagnostics { request_id, result } => {
                            if request_id != app.diagnostics.request_id {
                                tracing::trace!(request_id, current_id = app.diagnostics.request_id, "tui stale diagnostics dropped");
                                continue;
                            }
                            app.diagnostics.page.pending_requests =
                                app.diagnostics.page.pending_requests.saturating_sub(1);
                            match *result {
                                Ok(response) => match response {
                                Reply::Status {
                                            uptime_secs,
                                            daemon_pid,
                                            accounts,
                                            total_messages,
                                            sync_statuses,
                                            degraded,
                                            recovery,
                                            semantic_runtime,
                                            ..
                                        } => {
                                    app.apply_status_snapshot(StatusSnapshot {
                                        uptime_secs,
                                        daemon_pid,
                                        accounts,
                                        total_messages,
                                        sync_statuses,
                                        degraded,
                                        indexing_power_saving: semantic_runtime
                                            .and_then(|runtime| runtime.power_saving),
                                        freshness: None,
                                    });
                                    app.apply_recovery_status_snapshot(recovery);
                                }
                                Reply::DoctorReport { report } => {
                                    app.diagnostics.page.doctor = Some(report);
                                }
                                Reply::EventLogEntries { entries } => {
                                    app.diagnostics.page.events = entries;
                                }
                                Reply::LogLines { lines } => {
                                    app.diagnostics.page.logs = lines;
                                }
                                Reply::ActivityEntries { entries, .. } => {
                                    app.diagnostics.page.activity = entries;
                                }
                                Reply::Jobs { jobs } => {
                                    app.diagnostics.page.jobs = jobs;
                                }
                                _ => {}
                                },
                                Err(Error::Daemon { message, .. }) => {
                                    app.diagnostics.page.status = Some(message);
                                }
                                Err(e) => {
                                    app.diagnostics.page.status =
                                        Some(format!("Diagnostics error: {e}"));
                                }
                            }
                        }
                        AsyncResult::Status {
                            request_id,
                            result: Ok(snapshot),
                        } => {
                            if request_id != app.diagnostics.status_request_id {
                                tracing::trace!(request_id, current_id = app.diagnostics.status_request_id, "tui stale status dropped");
                                continue;
                            }
                            app.apply_status_snapshot(snapshot);
                        }
                        AsyncResult::Recovery { owner, request, result } => {
                            let is_preview_request = matches!(
                                &request,
                                Command::ActivateRecovery(ops::ActivateRecovery { dry_run: true, .. })
                                    | Command::PrepareRecoveredDraft(ops::PrepareRecoveredDraft { dry_run: true, .. })
                            );
                            if is_preview_request {
                                app.diagnostics.page.recovery_preview = None;
                            }
                            match *result {
                            Ok(Reply::RecoveryAction { action }) => {
                                let is_preview = action.dry_run;
                                if is_preview {
                                    app.apply_recovery_preview_result(owner, request, action);
                                } else {
                                    app.diagnostics.page.recovery_preview = None;
                                    app.status_message = Some(if action.prepared_draft.is_some() {
                                        "New draft prepared. Review it normally before sending.".into()
                                    } else {
                                        "Recovery activated. Original drafts and intentions remain held.".into()
                                    });
                                    app.apply_recovery_status_snapshot(Some(action.status));
                                }
                            }
                            Ok(_) => {
                                app.status_message = Some("Recovery action returned an unexpected response.".into());
                            }
                            Err(error) => {
                                app.status_message = Some(format!("Recovery action failed: {error}"));
                            }
                        }
                        },
                        AsyncResult::Status {
                            request_id,
                            result: Err(e),
                        } => {
                            if request_id != app.diagnostics.status_request_id {
                                tracing::trace!(request_id, current_id = app.diagnostics.status_request_id, "tui stale status dropped");
                                continue;
                            }
                            app.status_message = Some(format!("Status refresh failed: {e}"));
                        }
                        AsyncResult::Accounts(Ok(accounts)) => {
                            app.accounts.page.accounts = accounts;
                            app.accounts.page.selected_index = app
                                .accounts
                                .page
                                .selected_index
                                .min(app.accounts.page.accounts.len().saturating_sub(1));
                            if app.accounts.page.accounts.is_empty() {
                                app.accounts.page.onboarding_required = true;
                            } else {
                                app.accounts.page.onboarding_required = false;
                                app.accounts.page.onboarding_modal_open = false;
                            }
                        }
                        AsyncResult::Accounts(Err(e)) => {
                            app.accounts.page.status = Some(format!("Accounts error: {e}"));
                        }
                        AsyncResult::Labels(Ok(labels)) => {
                            apply_labels_refresh(&mut app, labels);
                        }
                        AsyncResult::Labels(Err(e)) => {
                            app.status_message = Some(format!("Label refresh failed: {e}"));
                        }
                        AsyncResult::AllEnvelopes(Ok(envelopes)) => {
                            apply_all_envelopes_refresh(&mut app, envelopes);
                        }
                        AsyncResult::AllEnvelopes(Err(e)) => {
                            app.mailbox.mailbox_loading_message = None;
                            app.status_message =
                                Some(format!("Mailbox refresh failed: {e}"));
                        }
                        AsyncResult::AccountOperation(Ok(result)) => {
                            let was_switch = app.accounts.pending_switch;
                            app.accounts.pending_switch = false;
                            app.apply_account_operation_result(result);
                            if was_switch {
                                app.handle_account_switch_complete();
                            }
                        }
                        AsyncResult::AccountOperation(Err(e)) => {
                            app.finish_identity_write(None);
                            app.accounts.pending_switch = false;
                            app.mailbox.mailbox_loading_message = None;
                            app.accounts.page.operation_in_flight = false;
                            app.accounts.page.throbber = Default::default();
                            app.accounts.page.status = Some(format!("Account error: {e}"));
                            app.modals.error = Some(app::ErrorModalState::new(
                                "Account Operation Failed",
                                format!("The account test or save request failed.\n\n{e}"),
                            ));
                        }
                        AsyncResult::AccountDiscovery { email, result } => {
                            app.apply_account_discovery(&email, result);
                        }
                        AsyncResult::AuthSession(session) => {
                            use mxr_sdk::types::AuthSessionStateData;
                            match session.state {
                                AuthSessionStateData::WaitingForUser => {
                                    app.accounts.page.active_auth_session = Some(session);
                                }
                                AuthSessionStateData::Authorized => {
                                    app.accounts.page.active_auth_session = None;
                                    if let Some(account) =
                                        app.accounts.pending_auth_session_account.take()
                                    {
                                        let bg2 = bg.clone();
                                        let _ = submit_task(&queued, async move {
                                            use crate::account_workflow::run_post_auth_save_workflow;
                                            let result =
                                                run_post_auth_save_workflow(&bg2, account).await;
                                            AsyncResult::AccountOperation(result)
                                        });
                                    } else {
                                        app.accounts.page.operation_in_flight = false;
                                        app.accounts.page.throbber = Default::default();
                                    }
                                }
                                AuthSessionStateData::Failed => {
                                    let err = session
                                        .error
                                        .unwrap_or_else(|| "Authorization failed".into());
                                    app.accounts.page.active_auth_session = None;
                                    app.accounts.pending_auth_session_account = None;
                                    app.accounts.page.operation_in_flight = false;
                                    app.accounts.page.throbber = Default::default();
                                    app.accounts.page.status = Some(format!("Auth error: {err}"));
                                    app.modals.error = Some(app::ErrorModalState::new(
                                        "Outlook Authorization Failed",
                                        format!("Microsoft authorization failed.\n\n{err}"),
                                    ));
                                }
                                AuthSessionStateData::Cancelled => {
                                    app.accounts.page.active_auth_session = None;
                                    app.accounts.pending_auth_session_account = None;
                                    app.accounts.page.operation_in_flight = false;
                                    app.accounts.page.throbber = Default::default();
                                }
                                AuthSessionStateData::Starting => {}
                            }
                        }
                        AsyncResult::BugReport(Ok(content)) => {
                            submit_bug_report_write(&local_io, content);
                        }
                        AsyncResult::BugReport(Err(e)) => {
                            app.diagnostics.page.status = Some(format!("Bug report error: {e}"));
                        }
                        AsyncResult::AttachmentFile {
                            operation,
                            result: Ok(file),
                        } => {
                            app.resolve_attachment_file(&file);
                            let action = match operation {
                                AttachmentOperation::Open => "Opened",
                                AttachmentOperation::Download => "Downloaded",
                            };
                            let message = format!("{action} {} -> {}", file.filename, file.path);
                            app.mailbox.attachment_panel.status = Some(message.clone());
                            app.status_message = Some(message);
                        }
                        AsyncResult::AttachmentFile {
                            result: Err(e), ..
                        } => {
                            let message = format!("Attachment error: {e}");
                            app.mailbox.attachment_panel.status = Some(message.clone());
                            app.status_message = Some(message);
                        }
                        AsyncResult::LabelEnvelopes(Ok(envelopes)) => {
                            let selected_id =
                                app.selected_mail_row().map(|row| row.representative.id);
                            let mut envelopes = envelopes;
                            app.pending_optimistic.apply(&mut envelopes);
                            app.mailbox.envelopes = envelopes;
                            if app.mailbox.pending_active_label.is_some() {
                                app.mailbox.active_label = app.mailbox.pending_active_label.take();
                                app.clear_selection();
                            }
                            restore_mail_list_selection(&mut app, selected_id);
                            app.queue_body_window();
                            app.mailbox.pending_commitment_counts_refresh = true;
                        }
                        AsyncResult::LabelEnvelopes(Err(e)) => {
                            app.mailbox.pending_active_label = None;
                            app.status_message = Some(format!("Label filter failed: {e}"));
                        }
                        AsyncResult::HtmlRendered => app.html_render_landed(),
                        AsyncResult::Bodies {
                            requested,
                            result: Ok((bodies, failures)),
                        } => {
                            app.resolve_body_batch(requested, bodies, failures);
                        }
                        AsyncResult::Bodies { requested, result: Err(e) } => {
                            let message = e.to_string();
                            for message_id in requested {
                                app.resolve_body_fetch_error(&message_id, message.clone());
                            }
                        }
                        AsyncResult::HtmlImageAssets {
                            message_id,
                            allow_remote,
                            result: Ok(assets),
                        } => {
                            app.resolve_html_image_assets_success(
                                message_id,
                                assets,
                                allow_remote,
                            );
                        }
                        AsyncResult::HtmlImageAssets {
                            message_id,
                            result: Err(error),
                            ..
                        } => {
                            app.resolve_html_image_assets_error(&message_id, error.to_string());
                        }
                        AsyncResult::HtmlImageDecoded { key, result: Ok(image) } => {
                            if let Some(support) = app.html_image_support.as_ref() {
                                let protocol =
                                    support.build_protocol(image, key.clone(), result_tx.clone());
                                app.resolve_html_image_protocol(&key, protocol);
                            } else {
                                app.resolve_html_image_failure(
                                    &key,
                                    "terminal image support unavailable".into(),
                                );
                            }
                        }
                        AsyncResult::HtmlImageDecoded { key, result: Err(error) } => {
                            app.resolve_html_image_failure(&key, error.to_string());
                        }
                        AsyncResult::HtmlImageResized { key, result: Ok(response) } => {
                            app.resolve_html_image_resize(&key, response);
                        }
                        AsyncResult::HtmlImageResized { key, result: Err(error) } => {
                            app.resolve_html_image_failure(&key, error.to_string());
                        }
                        AsyncResult::Thread {
                            thread_id,
                            request_id,
                            result: Ok((thread, messages, summary)),
                        } => {
                            if request_id != app.mailbox.thread_request_id {
                                tracing::trace!(request_id, current_id = app.mailbox.thread_request_id, "tui stale thread dropped");
                                continue;
                            }
                            app.resolve_thread_success(thread, messages, summary);
                            let _ = thread_id;
                        }
                        AsyncResult::Thread {
                            thread_id,
                            request_id,
                            result: Err(e),
                        } => {
                            if request_id != app.mailbox.thread_request_id {
                                tracing::trace!(request_id, current_id = app.mailbox.thread_request_id, "tui stale thread dropped");
                                continue;
                            }
                            app.resolve_thread_fetch_error(&thread_id);
                            app.status_message = Some(format!("Thread load failed: {e}"));
                        }
                        AsyncResult::MutationResult {
                            id,
                            best_effort,
                            retry,
                            sync_request_pending_failure,
                            outcome,
                        } => {
                            app.finish_pending_mutation(id);
                            match *outcome {
                                Ok(effect) => {
                                    app.finish_compose_mutation(id);
                                    let _ = app.mutation_snapshots.take(id);
                                    app.pending_optimistic.clear(id);
                                    let show_completion_status = app.pending_mutation_count == 0;
                                    let effect = app.with_done_note(id, effect);
                                    let archive_step = app.take_archive_step(id);
                                    app.complete_mutation(id, effect, show_completion_status);
                                    if let Some((step, reader_on_it)) = archive_step {
                                        app.finish_archive_step(step, reader_on_it);
                                    }
                                    if app.mailbox.mailbox_view
                                        == crate::app::MailboxView::CalendarInvites
                                    {
                                        app.mailbox.pending_calendar_invites_refresh = true;
                                    }
                                    app.refresh_places();
                                }
                                Err(e) => {
                                    if app.should_retry_mutation_failure(&e) {
                                        if let Some(retry) = retry {
                                            app.schedule_mutation_retry(*retry, &e);
                                            continue;
                                        }
                                    }
                                    if sync_request_pending_failure {
                                        handle_sync_request_failed(&mut app);
                                    }
                                    let _ = app.take_archive_step(id);
                                    app.handle_mutation_failure_result(id, best_effort, &e);
                                }
                            }
                        }
                        AsyncResult::ComposeReady(Ok(data)) => {
                            app.note_focus_compose(data.intent, &data.draft_path);
                            let status = run_with_terminal_suspended(&mut terminal, &mut events, || {
                                let editor = mxr_compose::editor::resolve_editor(None);
                                std::process::Command::new(&editor)
                                    .arg(format!("+{}", data.cursor_line))
                                    .arg(&data.draft_path)
                                    .status()
                            });
                            handle_compose_editor_status(&mut app, &data, status, &bg).await;
                        }
                        AsyncResult::ComposeReady(Err(e)) => {
                            app.compose.assist_after_editor = false;
                            app.compose.remind_after_editor = false;
                            app.status_message = Some(format!("Compose error: {e}"));
                        }
                        AsyncResult::DraftEditReady(Ok(data)) => {
                            let status = run_with_terminal_suspended(&mut terminal, &mut events, || {
                                let editor = mxr_compose::editor::resolve_editor(None);
                                std::process::Command::new(&editor)
                                    .arg(&data.path)
                                    .status()
                            });
                            handle_draft_edit_status(&mut app, &data, status, &bg).await;
                        }
                        AsyncResult::DraftEditReady(Err(e)) => {
                            app.status_message = Some(format!("Edit draft error: {e}"));
                        }
                        AsyncResult::ReplyContextWarmed {
                            message_id,
                            generation,
                            reply,
                            reply_all,
                        } => {
                            let reply_ok = (*reply).ok();
                            let reply_all_ok = (*reply_all).ok();
                            let cached = app.compose.cache_warmed_reply_context(
                                generation,
                                message_id.clone(),
                                reply_ok.as_ref(),
                                reply_all_ok.as_ref(),
                            );
                            if let Some(deferred) = app.compose.deferred_compose.take() {
                                if deferred.message_id == message_id {
                                    app.status_message = None;
                                    let preloaded = match (cached, deferred.reply_all) {
                                        (false, _) => None,
                                        (true, true) => reply_all_ok,
                                        (true, false) => reply_ok,
                                    };
                                    app.compose.pending_compose = Some(
                                        if deferred.reply_all {
                                            crate::app::ComposeAction::ReplyAll {
                                                message_id: deferred.message_id,
                                                account_id: deferred.account_id,
                                                preloaded,
                                            }
                                        } else {
                                            crate::app::ComposeAction::Reply {
                                                message_id: deferred.message_id,
                                                account_id: deferred.account_id,
                                                preloaded,
                                            }
                                        },
                                    );
                                } else {
                                    app.compose.deferred_compose = Some(deferred);
                                }
                            }
                        }
                        AsyncResult::ExportResult(Ok(msg)) => {
                            app.status_message = Some(msg);
                        }
                        AsyncResult::ExportResult(Err(e)) => {
                            app.status_message = Some(format!("Export failed: {e}"));
                        }
                        AsyncResult::Unsubscribe(Ok(result)) => {
                            if !result.archived_ids.is_empty() {
                                let undoable = app.search.page.removed.take();
                                app.apply_removed_message_ids(&result.archived_ids);
                                app.search.page.removed = undoable;
                            }
                            app.status_message = Some(result.message);
                            app.mailbox.pending_subscriptions_refresh = true;
                        }
                        AsyncResult::Unsubscribe(Err(e)) => {
                            app.status_message = Some(format!("Unsubscribe not finished: {e}"));
                        }
                        AsyncResult::Subscriptions(Ok(subscriptions)) => {
                            app.set_subscriptions(subscriptions);
                        }
                        AsyncResult::Subscriptions(Err(e)) => {
                            app.status_message = Some(format!("Subscriptions error: {e}"));
                        }
                        AsyncResult::Snoozed(Ok((snoozed, envelopes))) => {
                            app.set_snoozed(snoozed, envelopes);
                        }
                        AsyncResult::Snoozed(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load Snoozed: {e}"));
                        }
                        AsyncResult::OwedReplies(Ok((rows, people))) => {
                            if rows.is_empty() && !app.mailbox.owed_page.entries.is_empty() {
                                app.status_message = Some(match people {
                                    Some(people) if people.others > 0 => format!(
                                        "Low tide. That's everyone you write with. {} who wrote to you {} in Messages.",
                                        if people.others == 1 {
                                            "1 other".to_string()
                                        } else {
                                            format!("{} others", people.others)
                                        },
                                        if people.others == 1 { "is" } else { "are" },
                                    ),
                                    _ => crate::app::LOW_TIDE.to_string(),
                                });
                            }
                            app.mailbox.owed_page.entries = rows;
                            app.mailbox.owed_page.people = people;
                            app.mailbox.selected_index = app
                                .mailbox
                                .selected_index
                                .min(app.mailbox.owed_page.entries.len().saturating_sub(1));
                        }
                        AsyncResult::OwedReplies(Err(e)) => {
                            app.status_message = Some(format!("Owed replies error: {e}"));
                        }
                        AsyncResult::SweepPreview(Ok(confirm)) => app.show_sweep_preview(confirm),
                        AsyncResult::SweepPreview(Err(e)) => {
                            app.status_message = Some(format!("Couldn't preview the sweep: {e}"));
                        }
                        AsyncResult::PlaceSwept(Ok((archived, undo_ids))) => {
                            app.finish_sweep(archived, undo_ids);
                        }
                        AsyncResult::PlaceSwept(Err(e)) => {
                            app.refresh_places();
                            app.status_message = Some(format!("Sweep stopped: {e}"));
                        }
                        AsyncResult::Now(Ok(loaded)) => {
                            let (now, guide) = *loaded;
                            app.set_now(now, guide);
                            if !app.mailbox.startup_modes_warmed
                                && !app.is_paired_remote_read_only()
                            {
                                app.mailbox.startup_modes_warmed = true;
                                warm_sibling_modes(&app, &bg, &bg_low);
                            }
                        }
                        AsyncResult::Now(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load Now: {e}"));
                        }
                        AsyncResult::Arrivals(Ok(arrivals)) => app.set_arrivals(*arrivals),
                        AsyncResult::Arrivals(Err(e)) => {
                            tracing::warn!(error = %e, "arrivals line unavailable");
                        }
                        AsyncResult::ArrivalsList(fetch, Ok(list)) => {
                            app.set_arrivals_list(&fetch, *list);
                        }
                        AsyncResult::ArrivalsList(_, Err(e)) => {
                            app.status_message = Some(format!("Couldn't list them: {e}"));
                        }
                        AsyncResult::ArrivalModes(result) => {
                            app.mailbox.trust.chips_in_flight = false;
                            match result {
                                Ok(items) => app.mailbox.trust.set_chips(items),
                                Err(e) => tracing::warn!(error = %e, "mode chips unavailable"),
                            }
                        }
                        AsyncResult::Moved(outcome, not_sure) => {
                            app.after_move(&outcome, not_sure);
                        }
                        AsyncResult::Messages(Ok(loaded)) => {
                            let (messages, guide) = *loaded;
                            app.set_messages(messages, guide);
                        }
                        AsyncResult::Messages(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load Messages: {e}"));
                        }
                        AsyncResult::PersonPage(row_id, topic, Ok(page)) => {
                            app.set_person_page(row_id, topic, *page);
                        }
                        AsyncResult::PersonPage(_, _, Err(e)) => {
                            app.status_message = Some(format!("Couldn't load the person: {e}"));
                        }
                        AsyncResult::MessagesAck(Ok(plan)) => {
                            app.show_messages_ack(*plan, std::time::Instant::now());
                        }
                        AsyncResult::MessagesAck(Err(e)) => {
                            app.status_message = Some(format!("Got it isn't possible here: {e}"));
                        }
                        AsyncResult::Rail(Ok(rail)) => app.mailbox.rail = Some(rail),
                        AsyncResult::Rail(Err(e)) => {
                            tracing::debug!(error = %e, "rail fetch failed");
                        }
                        AsyncResult::NowDigestPreview(Ok(preview)) => {
                            app.show_now_digest_preview(preview);
                        }
                        AsyncResult::UpdatesLetGoPreview(Ok((line, preview))) => {
                            app.show_updates_let_go_preview(line, preview);
                        }
                        AsyncResult::LatestCodes(Ok(codes)) => app.copy_latest_code(&codes),
                        AsyncResult::LatestCodes(Err(e)) => {
                            app.status_message = Some(format!("Couldn't find a code: {e}"));
                        }
                        AsyncResult::NowDigestPreview(Err(e))
                        | AsyncResult::UpdatesLetGoPreview(Err(e)) => {
                            app.status_message = Some(format!("Couldn't preview: {e}"));
                        }
                        AsyncResult::ReadingEdition(Ok(loaded)) => {
                            let (edition, guide) = *loaded;
                            app.set_reading_edition(edition, guide);
                        }
                        AsyncResult::ReadingEdition(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load Newsletters: {e}"));
                        }
                        AsyncResult::ReadingItem(key, Ok(detail)) => {
                            app.set_reading_item(&key, *detail);
                        }
                        AsyncResult::ReadingItem(key, Err(e)) => {
                            app.reading_item_failed(&key, &e.to_string());
                        }
                        AsyncResult::ReadingArticle(key, Ok(fetch)) => {
                            app.set_reading_article(&key, fetch);
                            app.refresh_reading();
                        }
                        AsyncResult::ReadingArticle(_, Err(e)) => {
                            app.status_message = Some(format!("Couldn't fetch the article: {e}"));
                        }
                        AsyncResult::ReadingLetGoPreview(thread_ids, Ok(items)) => {
                            app.show_reading_let_go_preview(&thread_ids, items);
                        }
                        AsyncResult::ReadingUnsubscribePreview(target, Ok(result)) => {
                            app.show_reading_unsubscribe_preview(target, *result);
                        }
                        AsyncResult::ReadingLetGoPreview(_, Err(e))
                        | AsyncResult::ReadingUnsubscribePreview(_, Err(e)) => {
                            app.status_message = Some(format!("Couldn't preview: {e}"));
                        }
                        AsyncResult::ReadingOriginal(Ok(text)) => app.set_reading_original(text),
                        AsyncResult::ReadingOriginal(Err(e)) => {
                            app.status_message = Some(format!("Couldn't read the email: {e}"));
                        }
                        AsyncResult::Updates(Ok(loaded)) => {
                            let (digest, guide) = *loaded;
                            app.set_updates_digest(digest, guide);
                        }
                        AsyncResult::Updates(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load Notices: {e}"));
                        }
                        AsyncResult::TodoRunway(Ok((runway, guide))) => {
                            app.set_todo_runway(runway, guide);
                        }
                        AsyncResult::TodoRunway(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load Todos: {e}"));
                        }
                        AsyncResult::TodoExpired(Ok(todos)) => app.set_todo_expired(todos),
                        AsyncResult::MicrosoftTodo(Ok(answer)) => app.microsoft_todo_answer(*answer),
                        AsyncResult::MicrosoftTodo(Err(error)) => {
                            app.mailbox.todo_page.microsoft_busy = false;
                            app.mailbox.todo_page.microsoft_preview = None;
                            app.status_message = Some(format!("Microsoft To Do: {error}"));
                        }
                        AsyncResult::TodoCatchup(Ok(catchup)) => app.set_todo_catchup(catchup),
                        AsyncResult::TodoExpired(Err(e)) | AsyncResult::TodoCatchup(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load the list: {e}"));
                        }
                        AsyncResult::TodoCatchupPreview(Ok(preview)) => {
                            app.show_catchup_preview(preview);
                        }
                        AsyncResult::TodoCatchupPreview(Err(e)) => {
                            app.status_message = Some(format!("Couldn't preview: {e}"));
                        }
                        AsyncResult::TodoResolutionPreview(todo_id, suggestion_id, Ok(preview)) => {
                            app.show_resolution_preview(todo_id, suggestion_id, preview);
                        }
                        AsyncResult::TodoResolutionPreview(_, _, Err(e)) => {
                            app.status_message = Some(format!("Couldn't review that resolution: {e}"));
                        }
                        AsyncResult::FocusQueue { owed, reply_later } => {
                            app.set_focus_sources(owed, reply_later);
                        }
                        AsyncResult::Desk(Ok(desk)) => app.set_desk(desk),
                        AsyncResult::Desk(Err(e)) => {
                            app.status_message = Some(format!("Desk error: {e}"));
                        }
                        AsyncResult::CalendarInvites(Ok(invites)) => {
                            app.mailbox.calendar_invites_page.entries = invites;
                            if app.screen == crate::app::Screen::Mailbox
                                && app.mailbox.mailbox_view
                                    == crate::app::MailboxView::CalendarInvites
                            {
                                app.mailbox.selected_index = app.mailbox.selected_index.min(
                                    app.mailbox
                                        .calendar_invites_page
                                        .total_count()
                                        .saturating_sub(1),
                                );
                            }
                        }
                        AsyncResult::CalendarInvites(Err(e)) => {
                            app.status_message = Some(format!("Calendar invites error: {e}"));
                        }
                        AsyncResult::CalendarEvents(Ok(events)) => {
                            app.mailbox.calendar_invites_page.events = events;
                            if app.screen == crate::app::Screen::Mailbox
                                && app.mailbox.mailbox_view
                                    == crate::app::MailboxView::CalendarInvites
                            {
                                app.mailbox.selected_index = app.mailbox.selected_index.min(
                                    app.mailbox
                                        .calendar_invites_page
                                        .total_count()
                                        .saturating_sub(1),
                                );
                            }
                        }
                        AsyncResult::CalendarEvents(Err(e)) => {
                            app.status_message = Some(format!("Calendar events error: {e}"));
                        }
                        AsyncResult::CalDavEvents(Ok(caldav)) => {
                            app.mailbox.calendar_invites_page.caldav_events = caldav.events;
                            app.mailbox.calendar_invites_page.caldav_connected = caldav.connected;
                            app.mailbox.calendar_invites_page.caldav_host = caldav.host;
                            if app.screen == crate::app::Screen::Mailbox
                                && app.mailbox.mailbox_view
                                    == crate::app::MailboxView::CalendarInvites
                            {
                                app.mailbox.selected_index = app.mailbox.selected_index.min(
                                    app.mailbox
                                        .calendar_invites_page
                                        .total_count()
                                        .saturating_sub(1),
                                );
                            }
                        }
                        AsyncResult::CalDavEvents(Err(e)) => {
                            app.status_message = Some(format!("CalDAV calendar error: {e}"));
                        }
                        AsyncResult::CalendarIcsExported(Ok(path)) => {
                            app.status_message = Some(format!("Exported .ics to {path}"));
                        }
                        AsyncResult::CalendarIcsExported(Err(e)) => {
                            app.status_message = Some(format!("Calendar export failed: {e}"));
                        }
                        AsyncResult::RecordsLedger(Ok(loaded)) => {
                            let (ledger, guide) = *loaded;
                            app.set_records_ledger(ledger, guide);
                        }
                        AsyncResult::RecordsLedger(Err(e)) => {
                            app.status_message = Some(format!("Couldn't load Records: {e}"));
                        }
                        AsyncResult::RecordsAnswer(Ok(answer)) => {
                            app.status_message = None;
                            app.set_records_answer(*answer);
                        }
                        AsyncResult::RecordCard(Ok(record)) => app.set_record_card(*record),
                        AsyncResult::RecordSubscriptions(Ok(data)) => {
                            app.set_record_subscriptions(*data);
                        }
                        AsyncResult::RecordsExport(Ok(export)) => app.show_export(*export),
                        AsyncResult::RecordFixPreview(Ok(preview)) => app.show_fix_preview(*preview),
                        AsyncResult::RecordFixPreview(Err(e)) => app.show_fix_error(e.to_string()),
                        AsyncResult::RecordFilePreview(Ok(preview)) => {
                            app.show_file_preview(*preview);
                        }
                        AsyncResult::RecordsAnswer(Err(e))
                        | AsyncResult::RecordCard(Err(e))
                        | AsyncResult::RecordSubscriptions(Err(e))
                        | AsyncResult::RecordsExport(Err(e))
                        | AsyncResult::RecordFilePreview(Err(e)) => {
                            app.status_message = Some(format!("Records: {e}"));
                        }
                        AsyncResult::RecordEnvelopeOpened(Ok((envelope, body))) => {
                            if let Some(body) = body {
                                app.mailbox.body_cache.insert(envelope.id.clone(), body);
                            }
                            app.cache_envelope(envelope.clone());
                            app.open_record_envelope(envelope);
                        }
                        AsyncResult::RecordEnvelopeOpened(Err(e)) => {
                            app.status_message = Some(format!("Open email failed: {e}"));
                        }
                        AsyncResult::TodoEnvelopeOpened(Ok((envelope, body)), link) => {
                            if let Some(body) = body {
                                app.mailbox.body_cache.insert(envelope.id.clone(), body);
                            }
                            app.cache_envelope(envelope.clone());
                            app.open_todo_envelope(envelope, link);
                        }
                        AsyncResult::TodoEnvelopeOpened(Err(e), _) => {
                            app.status_message = Some(format!("Open email failed: {e}"));
                        }
                        AsyncResult::VoiceSourceOpened(id, result) => {
                            if !app.compose.viewing_voice_source || app.compose.assist_review.is_none() || id != app.compose.voice_source_request_id {
                                continue;
                            }
                            match result {
                                Ok((envelope, body)) => {
                                    if let Some(body) = body {
                                        app.mailbox.body_cache.insert(envelope.id.clone(), body);
                                    }
                                    app.cache_envelope(envelope.clone());
                                    app.screen = crate::app::Screen::Mailbox;
                                    app.open_invite_envelope(envelope);
                                    app.status_message = Some("Esc returns to the writing proof".into());
                                }
                                Err(e) => {
                                    app.compose.viewing_voice_source = false;
                                    app.status_message = Some(format!("Open voice example failed: {e}"));
                                }
                            }
                        }
                        AsyncResult::InviteEnvelopeOpened(Ok((envelope, body))) => {
                            if let Some(body) = body {
                                app.mailbox.body_cache.insert(envelope.id.clone(), body);
                            }
                            app.cache_envelope(envelope.clone());
                            app.open_invite_envelope(envelope);
                        }
                        AsyncResult::InviteEnvelopeOpened(Err(e)) => {
                            app.status_message = Some(format!("Open invite failed: {e}"));
                        }
                        AsyncResult::EmailPrefetched {
                            message_id,
                            envelope,
                            body,
                        } => {
                            app.mailbox.in_flight_envelope_prefetches.remove(&message_id);
                            if let Some(envelope) = envelope {
                                app.cache_envelope(envelope);
                            }
                            if let Some(body) = body {
                                app.mailbox.body_cache.insert(message_id, body);
                            }
                        }
                        AsyncResult::WarmMessages(loaded) => {
                            if app.mailbox.messages_page.messages.is_none() {
                                let (messages, guide) = *loaded;
                                app.set_messages(messages, guide);
                            }
                        }
                        AsyncResult::WarmTodoRunway(loaded) => {
                            if app.mailbox.todo_page.runway.is_none() {
                                let (runway, guide) = *loaded;
                                app.set_todo_runway(runway, guide);
                            }
                        }
                        AsyncResult::WarmUpdates(loaded) => {
                            if app.mailbox.updates_page.digest.is_none() {
                                let (digest, guide) = *loaded;
                                app.set_updates_digest(digest, guide);
                            }
                        }
                        AsyncResult::WarmReadingEdition(loaded) => {
                            if app.mailbox.reading_page.edition.is_none() {
                                let (edition, guide) = *loaded;
                                app.set_reading_edition(edition, guide);
                            }
                        }
                        AsyncResult::WarmRecordsLedger(loaded) => {
                            if app.mailbox.records_page.ledger.is_none() {
                                let (ledger, guide) = *loaded;
                                app.set_records_ledger(ledger, guide);
                            }
                        }
                        AsyncResult::Briefing(Ok(briefing)) => {
                            app.modals.briefing.set_briefing(
                                briefing.body_markdown,
                                briefing.citations,
                                briefing.generated_at,
                                briefing.from_cache,
                            );
                        }
                        AsyncResult::Briefing(Err(e)) => {
                            app.modals.briefing.set_error(e.to_string());
                        }
                        AsyncResult::Whois(Ok(entity)) => {
                            app.modals.whois.set_entity(entity);
                        }
                        AsyncResult::Whois(Err(e)) => {
                            app.modals.whois.set_error(e.to_string());
                        }
                        AsyncResult::Expert(Ok(experts)) => {
                            app.modals.expert.set_experts(experts);
                        }
                        AsyncResult::Expert(Err(e)) => {
                            app.modals.expert.set_error(e.to_string());
                        }
                        AsyncResult::CommitmentCounts(counts) => {
                            app.mailbox.open_commitment_counts = counts;
                        }
                        AsyncResult::WorkspaceOwner(owner) => { if app.compose.workspace_owner.is_none() { app.compose.workspace_owner = Some(owner); } }
                        AsyncResult::ConnectionState(state) => {
                            app.set_connection_state(state);
                        }
                        AsyncResult::ReportedError(entry) => {
                            app.push_reported_error(entry);
                        }
                        AsyncResult::UndoCaptured(change, undo) => {
                            app.capture_undo(change, undo);
                        }
                        AsyncResult::SyncBatch(results) => {
                            handle_sync_batch(&mut app, results);
                        }
                        AsyncResult::SavedSearchMutation(Ok(())) => {
                            app.modals.pending_saved_search_refresh = true;
                        }
                        AsyncResult::SavedSearchMutation(Err(e)) => {
                            app.report_error(
                                "Saved search failed",
                                format!("Could not save: {e}"),
                            );
                        }
                        AsyncResult::SavedSearchListRefreshed(Ok(searches)) => {
                            app.mailbox.saved_searches = searches;
                            let bg_inner = bg.clone();
                            let _ = submit_task(&bg_low, async move {
                                let result = ipc_call(
                                    &bg_inner,
                                    ops::ListSavedSearchUnreadCounts,
                                )
                                .await;
                                AsyncResult::SavedSearchUnreadCountsRefreshed(result)
                            });
                        }
                        AsyncResult::SavedSearchListRefreshed(Err(e)) => {
                            app.report_warn(format!("Could not refresh saved searches: {e}"));
                        }
                        AsyncResult::SavedSearchUnreadCountsRefreshed(Ok(counts)) => {
                            app.mailbox.saved_search_unread_counts = counts;
                        }
                        AsyncResult::SavedSearchUnreadCountsRefreshed(Err(e)) => {
                            tracing::debug!(error = %e, "saved-search unread counts refresh failed");
                        }
                        AsyncResult::SemanticOperationResult(Ok(())) => {
                            if let Some(status) = app.status_message.as_deref() {
                                if status.starts_with("Enabling")
                                    || status.starts_with("Disabling")
                                    || status.starts_with("Reindexing")
                                    || status.starts_with("Backfilling")
                                    || status.starts_with("Installing semantic profile")
                                {
                                    app.status_message = Some("Semantic action complete".into());
                                }
                            }
                        }
                        AsyncResult::SemanticOperationResult(Err(e)) => {
                            app.report_error(
                                "Semantic action failed",
                                format!("The daemon returned: {e}"),
                            );
                        }
                        AsyncResult::PlatformModalLoaded { compose, title, mut result, send_recovery_preview } => {
                            if send_recovery_preview.is_some() { app.compose.send_recovery_preview = send_recovery_preview; }
                            if let Some(pending) = compose {
                                let pending = *pending;
                                result = result.map(|body| format!("{body}\n\nQuery scheduled delivery with draft:{} for account {}", pending.draft_id(), pending.account_id));
                                app.finish_compose_schedule(pending, result.is_ok());
                            }
                            app.modals.platform.title = title;
                            match result {
                                Ok(body) => app.modals.platform.set_body(body),
                                Err(e) => app.modals.platform.set_error(e.to_string()),
                            }
                        }
                        AsyncResult::ComposeAssistLoaded { pending, model, request_id, result } => {
                            let current_matches = app.compose.pending_send_confirm.as_ref()
                                .is_some_and(|current| current.draft_path == pending.draft_path);
                            if !current_matches
                                || !app.modals.platform.visible
                                || app.compose.assist_request_id != request_id
                            {
                                continue;
                            }
                            app.modals.platform.close();
                            match result {
                                Ok(proposal) => {
                                    if let Some(review) = app.compose.assist_review.as_mut().filter(|review| {
                                        review.pending.draft_path == pending.draft_path
                                    }) {
                                        review.push_proposal(proposal, model);
                                    } else {
                                        app.compose.assist_review = Some(app::ComposeAssistReview {
                                            pending: *pending,
                                            proposals: vec![proposal],
                                            proposal_models: vec![model],
                                            current_index: 0,
                                            note_input: None,
                                            proof_scroll_offset: 0,
                                            voice_source_index: 0,
                                            request_pending: false,
                                        });
                                    }
                                }
                                Err(error) => {
                                    if let Some(review) = app.compose.assist_review.as_mut() {
                                        review.request_pending = false;
                                    }
                                    app.report_error("Writing proof failed", error.to_string());
                                }
                            }
                        }
                        AsyncResult::ComposeModelsLoaded { pending, purpose, result } => {
                            if !app.modals.platform.visible
                                || app.modals.platform.title != "Choose a writing model"
                            {
                                continue;
                            }
                            app.modals.platform.close();
                            let still_owned = match purpose {
                                app::ComposeModelPickerPurpose::InitialDraft => app
                                    .compose
                                    .pending_send_confirm
                                    .as_ref()
                                    .is_some_and(|current| {
                                        current.draft_path == pending.draft_path
                                    }),
                                app::ComposeModelPickerPurpose::RetryProof => app
                                    .compose
                                    .assist_review
                                    .as_ref()
                                    .is_some_and(|review| {
                                        review.pending.draft_path == pending.draft_path
                                            && !review.request_pending
                                    }),
                            };
                            if !still_owned {
                                continue;
                            }
                            match result {
                                Ok(choices) => {
                                    app.compose.model_picker = Some(app::ComposeModelPicker {
                                        choices,
                                        selected_index: 0,
                                        pending,
                                        purpose,
                                    });
                                }
                                Err(error) => app.report_error(
                                    "Compose models unavailable",
                                    error.to_string(),
                                ),
                            }
                        }
                        AsyncResult::ComposeAssistAccepted { pending, request_id, reopen_editor, result } => {
                            if app.compose.assist_request_id != request_id {
                                continue;
                            }
                            app.modals.platform.close();
                            match result {
                                Ok((draft, safety)) => {
                                    let Some(body) = draft.content.markdown_source().map(str::to_owned) else {
                                        app.report_error("Accepted draft cannot be edited", "The stored draft is not Markdown.");
                                        continue;
                                    };
                                    let mut pending_send = *pending;
                                    pending_send.body = body;
                                    pending_send.draft_revision = draft.revision;
                                    pending_send.mode = app::PendingSendMode::SendOrSave;
                                    match safety {
                                        Ok(report) => {
                                            pending_send.override_token = report.issues.iter().find_map(|issue| issue.override_token.clone());
                                            pending_send.safety_report = Some(report);
                                            pending_send.safety_check_failed = None;
                                        }
                                        Err(error) => {
                                            pending_send.override_token = None;
                                            pending_send.safety_report = None;
                                            pending_send.safety_check_failed = Some(error.to_string());
                                        }
                                    }
                                    let content = match mxr_compose::draft_codec::draft_to_compose_file(&draft, &pending_send.fm.from) {
                                        Ok(content) => content,
                                        Err(error) => {
                                            app.compose.pending_send_confirm = Some(pending_send);
                                            app.report_error("Accepted draft cannot be reopened", error.to_string());
                                            continue;
                                        }
                                    };
                                    if let Err(error) = std::fs::write(&pending_send.draft_path, content) {
                                        app.compose.pending_send_confirm = Some(pending_send);
                                        app.report_error("Accepted draft file could not be updated", error.to_string());
                                        continue;
                                    }
                                    #[cfg(not(test))]
                                    if let Err(error) = crate::send_recovery_state::retain_reviewed_compose(
                                        &draft.account_id,
                                        &draft.id,
                                        &mxr_core::SendIdentity::for_draft(&draft),
                                        &pending_send.draft_path,
                                    ) {
                                        app.compose.pending_send_confirm = Some(pending_send);
                                        app.report_error("Accepted draft could not be tracked", error.to_string());
                                        continue;
                                    }
                                    if reopen_editor {
                                        app.compose.pending_send_confirm = None;
                                        app.compose.pending_compose = Some(app::ComposeAction::EditDraft {
                                            path: pending_send.draft_path,
                                            account_id: pending_send.account_id,
                                        });
                                    } else {
                                        app.compose.pending_send_confirm = Some(pending_send);
                                    }
                                }
                                Err(error) => app.report_error(
                                    "Could not confirm the accepted draft",
                                    format!(
                                        "The change may already be saved. Reopen the draft to check its current text before continuing. {error}"
                                    ),
                                ),
                            }
                        }
                        AsyncResult::AnalyticsResult { view, result } => {
                            if app.analytics.view != view {
                                continue;
                            }
                            app.analytics.loading = false;
                            let was_ok = result.is_ok();
                            match *result {
                                Ok(crate::async_result::AnalyticsResultPayload::Storage(rows)) => {
                                    app.analytics.storage_rows = rows;
                                }
                                Ok(
                                    crate::async_result::AnalyticsResultPayload::LargestMessages(
                                        rows,
                                    ),
                                ) => {
                                    app.analytics.largest_message_rows = rows;
                                }
                                Ok(crate::async_result::AnalyticsResultPayload::Stale(rows)) => {
                                    app.analytics.stale_rows = rows;
                                }
                                Ok(crate::async_result::AnalyticsResultPayload::Asymmetry(
                                    rows,
                                )) => {
                                    app.analytics.asymmetry_rows = rows;
                                }
                                Ok(crate::async_result::AnalyticsResultPayload::Decay(rows)) => {
                                    app.analytics.decay_rows = rows;
                                }
                                Ok(crate::async_result::AnalyticsResultPayload::CadenceDrift(
                                    rows,
                                )) => {
                                    app.analytics.cadence_drift_rows = rows;
                                }
                                Ok(crate::async_result::AnalyticsResultPayload::ResponseTime(
                                    summary,
                                )) => {
                                    app.analytics.response_time = Some(summary);
                                }
                                Ok(
                                    crate::async_result::AnalyticsResultPayload::Subscriptions(
                                        rows,
                                    ),
                                ) => {
                                    app.analytics.subscriptions = rows;
                                }
                                Ok(
                                    crate::async_result::AnalyticsResultPayload::SearchAggregation(
                                        rows,
                                    ),
                                ) => {
                                    app.analytics.search_aggregation_rows = rows;
                                }
                                Ok(crate::async_result::AnalyticsResultPayload::Wrapped(
                                    summary,
                                )) => {
                                    app.analytics.wrapped = Some(*summary);
                                }
                                Ok(
                                    crate::async_result::AnalyticsResultPayload::ContactsRefreshed {
                                        rows,
                                    },
                                ) => {
                                    app.status_message =
                                        Some(format!("Contacts refreshed: {rows} rows"));
                                    if app.analytics.view == crate::app::AnalyticsView::Contacts {
                                        app.analytics.refresh_pending = true;
                                    }
                                }
                                Err(e) => {
                                    app.analytics.error = Some(e.to_string());
                                    app.report_warn(format!(
                                        "Analytics request failed: {e}"
                                    ));
                                }
                            }
                            if was_ok {
                                app.analytics.mark_refreshed();
                            }
                        }
                        AsyncResult::Assistant { call, result } => {
                            app.apply_assistant_result(call, *result);
                        }
                        other => {
                            let Some(other) = handle_local_io_result(&mut app, other) else {
                                continue;
                            };
                            if let AsyncResult::DaemonEvent(event) = other {
                                handle_daemon_event(&mut app, event);
                            }
                        }
                    }
                }
            }
            _ = tokio::time::sleep(timeout) => {
                app.tick();
                let now = std::time::Instant::now();
                app.tick_connection_state(now);
                app.tick_pending_undo(now);
                app.tick_pending_invite_send(now);
                app.tick_messages_ack(now);
                app.tick_promise_prompts(now);
            }
        }

        if app.should_quit {
            break;
        }
    }

    Ok(())
}

fn answer_to<O: Operation>(reply: Reply) -> Result<O::Output, MxrError> {
    Ok(O::decode(reply)?)
}

fn undo_retry_count(message: &str) -> Option<u32> {
    let rest = message.strip_prefix("undo: partly done: restored ")?;
    let (_, rest) = rest.split_once(", ")?;
    let (failed, rest) = rest.split_once(' ')?;
    rest.starts_with("failed and can be retried")
        .then(|| failed.parse().ok())
        .flatten()
}

pub(crate) fn sweep_request(
    target: &crate::app::SweepTarget,
    dry_run: bool,
    preview_token: Option<String>,
) -> ops::SweepPlace {
    ops::SweepPlace {
        place: mxr_sdk::types::MailPlaceData::PaperTrail,
        account_id: Some(target.account_id.clone()),
        sender_email: Some(target.sender_email.clone()),
        dry_run,
        preview_token,
    }
}

async fn run_sweep(
    bg: &Mxr,
    confirm: crate::app::PendingSweepConfirm,
) -> Result<(u32, Vec<String>), MxrError> {
    let request = sweep_request(
        &confirm.target,
        false,
        confirm.preview.preview_token.clone(),
    );
    let job = match ipc_call(bg, request).await? {
        replies::PlaceSwept { job: Some(job), .. } => job,
        replies::PlaceSwept { job: None, .. } => return Ok((0, Vec::new())),
    };
    let job = bg.wait_for_job(job.job_id).await?;
    match job.error {
        Some(error) if job.progress.succeeded == 0 => Err(MxrError::Ipc(error)),
        _ => Ok((job.progress.succeeded, job.undo_ids)),
    }
}

pub(crate) fn desk_request() -> ops::GetDesk {
    ops::GetDesk {
        account_id: None,
        lane_limit: 25,
    }
}

#[cfg(test)]
mod tests;

pub(crate) fn mode_done_outcome(
    items: &[mxr_sdk::types::ModeDoneOutcomeData],
    mutation_id: Option<String>,
    undo_unavailable: bool,
) -> (
    Result<app::MutationEffect, MxrError>,
    Option<app::PendingUndo>,
) {
    let done = items.iter().filter(|item| item.error.is_none()).count();
    let mode = items
        .first()
        .map_or(mxr_sdk::types::ModeKindData::Messages, |item| item.mode);
    let mut copy = app::mode_done_copy(items, mode);
    let undo = mutation_id.map(|daemon_mutation_id| app::PendingUndo {
        action: app::UndoAction::Mutations(vec![daemon_mutation_id]),
        verb_past: "Done".into(),
        count: u32::try_from(done).unwrap_or(u32::MAX),
        applied_at: std::time::Instant::now(),
    });
    if !copy.is_empty() {
        if undo.is_some() {
            copy.push_str(" u to undo");
        } else if undo_unavailable {
            copy.push_str(" Its undo couldn't be saved.");
        }
    }
    let effect = match items.iter().find_map(|item| item.error.as_deref()) {
        Some(error) if done == 0 => Err(MxrError::Ipc(format!("Not done: {error}"))),
        _ => Ok(app::MutationEffect::ModeDone(copy)),
    };
    (effect, undo)
}

pub(crate) fn list_messages_request(
    filter: mxr_sdk::types::MessagesFilterData,
) -> ops::ListMessages {
    ops::ListMessages {
        account_id: None,
        turn: None,
        filter,
        limit: 50,
    }
}

async fn fetch_envelope_and_body(
    bg: &Mxr,
    message_id: mxr_core::MessageId,
    need_body: bool,
) -> Result<(mxr_core::Envelope, Option<mxr_core::MessageBody>), MxrError> {
    let (envelope, body) = tokio::join!(
        ipc_call(
            bg,
            ops::GetEnvelope {
                message_id: message_id.clone(),
            },
        ),
        async {
            if need_body {
                ipc_call(bg, ops::GetBody { message_id }).await.ok()
            } else {
                None
            }
        },
    );
    Ok((envelope?, body))
}

async fn fetch_mode_guide(
    bg: &Mxr,
    mode: &'static str,
    need_guide: bool,
) -> Option<mxr_sdk::types::ModeGuideData> {
    if !need_guide {
        return None;
    }
    match ipc_call(
        bg,
        ops::GetModeGuide {
            mode: Some(mode.into()),
        },
    )
    .await
    {
        Ok(mut guides) if !guides.is_empty() => Some(guides.remove(0)),
        _ => None,
    }
}

fn warm_sibling_modes(
    app: &App,
    bg: &Mxr,
    bg_low: &mpsc::UnboundedSender<crate::runtime::AsyncResultTask>,
) {
    if app.mailbox.messages_page.messages.is_none() {
        let bg = bg.clone();
        let filter = app.mailbox.messages_page.filter;
        let need_guide = app.mailbox.messages_page.guide.is_none();
        let _ = submit_task(bg_low, async move {
            match fetch_messages(&bg, filter, need_guide).await {
                Ok(loaded) => AsyncResult::WarmMessages(Box::new(loaded)),
                Err(_) => AsyncResult::HtmlRendered,
            }
        });
    }
    if app.mailbox.todo_page.runway.is_none() {
        let bg = bg.clone();
        let need_guide = app.mailbox.todo_page.guide.is_none();
        let _ = submit_task(bg_low, async move {
            match fetch_todo_runway(&bg, false, need_guide).await {
                Ok(loaded) => AsyncResult::WarmTodoRunway(Box::new(loaded)),
                Err(_) => AsyncResult::HtmlRendered,
            }
        });
    }
    if app.mailbox.updates_page.digest.is_none() {
        let bg = bg.clone();
        let need_guide = app.mailbox.updates_page.guide.is_none();
        let _ = submit_task(bg_low, async move {
            match fetch_updates(&bg, false, need_guide).await {
                Ok(loaded) => AsyncResult::WarmUpdates(Box::new(loaded)),
                Err(_) => AsyncResult::HtmlRendered,
            }
        });
    }
    if app.mailbox.reading_page.edition.is_none() {
        let bg = bg.clone();
        let need_guide = app.mailbox.reading_page.guide.is_none();
        let _ = submit_task(bg_low, async move {
            match fetch_reading_edition(&bg, false, need_guide).await {
                Ok(loaded) => AsyncResult::WarmReadingEdition(Box::new(loaded)),
                Err(_) => AsyncResult::HtmlRendered,
            }
        });
    }
    if app.mailbox.records_page.ledger.is_none() {
        let bg = bg.clone();
        let filter = app.mailbox.records_page.filter.clone();
        let need_guide = app.mailbox.records_page.guide.is_none();
        let _ = submit_task(bg_low, async move {
            let (ledger, guide) = tokio::join!(
                ipc_call(
                    &bg,
                    ops::ListRecords {
                        account_id: None,
                        filter,
                        limit: 200,
                        offset: 0,
                    },
                ),
                fetch_mode_guide(&bg, crate::app::ARCHIVE_MODE, need_guide),
            );
            match ledger {
                Ok(ledger) => AsyncResult::WarmRecordsLedger(Box::new((ledger, guide))),
                Err(_) => AsyncResult::HtmlRendered,
            }
        });
    }
}

async fn fetch_messages(
    bg: &Mxr,
    filter: mxr_sdk::types::MessagesFilterData,
    need_guide: bool,
) -> Result<
    (
        mxr_sdk::types::MessagesData,
        Option<mxr_sdk::types::ModeGuideData>,
    ),
    MxrError,
> {
    let (messages, guide) = tokio::join!(
        ipc_call(bg, list_messages_request(filter)),
        fetch_mode_guide(bg, crate::app::MESSAGES_MODE, need_guide),
    );
    Ok((messages?, guide))
}

pub(crate) fn updates_let_go_outcome(
    result: &mxr_sdk::types::UpdatesLetGoData,
) -> (
    Result<app::MutationEffect, MxrError>,
    Option<app::PendingUndo>,
) {
    let done = result
        .items
        .iter()
        .filter(|item| item.error.is_none())
        .count();
    if done == 0 && !result.items.is_empty() {
        let error = result
            .items
            .iter()
            .find_map(|item| item.error.as_deref())
            .unwrap_or("nothing changed");
        return (Err(MxrError::Ipc(format!("Not let go: {error}"))), None);
    }
    let undo = result
        .mutation_id
        .clone()
        .map(|daemon_mutation_id| app::PendingUndo {
            action: app::UndoAction::Mutations(vec![daemon_mutation_id]),
            verb_past: "Let go".into(),
            count: result.message_count,
            applied_at: std::time::Instant::now(),
        });
    let mut copy = crate::ui::sanitize::one_line(&result.line);
    if let Some(detail) = &result.detail {
        copy.push(' ');
        copy.push_str(&crate::ui::sanitize::one_line(detail));
    }
    if undo.is_some() {
        copy.push_str(" u to undo");
    } else if result.undo_unavailable {
        copy.push_str(" Its undo couldn't be saved.");
    }
    (Ok(app::MutationEffect::ModeDone(copy)), undo)
}

pub(crate) fn updates_pin_outcome(
    message_id: mxr_core::MessageId,
    prior_pinned: bool,
    status: String,
    changed: u32,
) -> (app::MutationEffect, Option<app::PendingUndo>) {
    let undo = (changed > 0).then(|| app::PendingUndo {
        action: app::UndoAction::UpdatesPin {
            message_id,
            pinned: prior_pinned,
        },
        verb_past: if prior_pinned { "Unpinned" } else { "Pinned" }.into(),
        count: 1,
        applied_at: std::time::Instant::now(),
    });
    (app::MutationEffect::RefreshUpdates(status), undo)
}

async fn preview_let_go(
    bg: &Mxr,
    cut: Option<chrono::DateTime<chrono::Utc>>,
    line: Option<app::LetGoLine>,
) -> Result<mxr_sdk::types::UpdatesLetGoData, MxrError> {
    let request = app::LetGoLine::request(line, cut, None);
    ipc_call(bg, request).await
}

async fn fetch_updates(
    bg: &Mxr,
    mark_seen: bool,
    need_guide: bool,
) -> Result<
    (
        mxr_sdk::types::UpdatesDigestData,
        Option<mxr_sdk::types::ModeGuideData>,
    ),
    MxrError,
> {
    let (digest, guide) = tokio::join!(
        ipc_call(
            bg,
            ops::GetUpdatesDigest {
                account_id: None,
                cut: None,
                mark_seen,
                expired: false,
            },
        ),
        fetch_mode_guide(bg, crate::app::UPDATES_MODE, need_guide),
    );
    Ok((digest?, guide))
}

async fn fetch_now(
    bg: &Mxr,
    need_guide: bool,
) -> Result<
    (
        mxr_sdk::types::NowData,
        Option<mxr_sdk::types::ModeGuideData>,
    ),
    MxrError,
> {
    let (now, guide) = tokio::join!(
        ipc_call(bg, ops::GetNow { account_id: None }),
        fetch_mode_guide(bg, crate::app::NOW_MODE, need_guide),
    );
    Ok((now?, guide))
}

async fn fetch_todo_runway(
    bg: &Mxr,
    mark_seen: bool,
    need_guide: bool,
) -> Result<
    (
        mxr_sdk::types::TodoRunwayData,
        Option<mxr_sdk::types::ModeGuideData>,
    ),
    MxrError,
> {
    let (runway, guide) = tokio::join!(
        ipc_call(
            bg,
            ops::GetTodoRunway {
                account_id: None,
                mark_seen,
            },
        ),
        fetch_mode_guide(bg, crate::app::TODO_MODE, need_guide),
    );
    Ok((runway?, guide))
}

pub(crate) fn records_undo(change: &mxr_sdk::types::RecordChangeData) -> Option<app::PendingUndo> {
    if change.dry_run {
        return None;
    }
    let undo = change.undo.clone()?;
    if !matches!(undo.kind.as_str(), "restore" | "dismiss" | "clear_fields") {
        return None;
    }
    let verb_past = match change.action.as_str() {
        "dismiss" => "Took out of Records",
        "restore" => "Brought back",
        "file" => "Filed",
        _ => "Changed",
    };
    Some(app::PendingUndo {
        verb_past: verb_past.into(),
        count: u32::try_from(undo.record_ids.len()).unwrap_or(u32::MAX),
        action: app::UndoAction::Records(undo),
        applied_at: std::time::Instant::now(),
    })
}

const RECORDS_ANSWER_LIST_LIMIT: u32 = 200;

fn spawn_trust_fetches(app: &mut App, bg: &Mxr, result_tx: &mpsc::UnboundedSender<AsyncResult>) {
    if let Some(fetch) = app.mailbox.trust.pending_list.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            let result = ipc_call(
                &bg,
                ops::ListArrivals {
                    account_id: None,
                    bucket: fetch.bucket,
                    since: Some(fetch.since),
                    until: Some(fetch.until),
                    limit: 200,
                },
            )
            .await
            .map(Box::new);
            AsyncResult::ArrivalsList(fetch, result)
        });
    }
    app.request_visible_chips();
    if let Some(message_ids) = app.mailbox.trust.pending_chips.take() {
        app.mailbox.trust.chips_in_flight = true;
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::ArrivalModes(ipc_call(&bg, ops::GetArrivalModes { message_ids }).await)
        });
    }
}

fn spawn_records_fetches(app: &mut App, bg: &Mxr, result_tx: &mpsc::UnboundedSender<AsyncResult>) {
    let page = &mut app.mailbox.records_page;
    if page.pending_refresh && page.showing_subscriptions() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::RecordSubscriptions(
                ipc_call(&bg, ops::ListRecordSubscriptions { account_id: None })
                    .await
                    .map(Box::new),
            )
        });
    }
    if std::mem::take(&mut page.pending_refresh) {
        let bg = bg.clone();
        let filter = page.filter.clone();
        let need_guide = page.guide.is_none();
        spawn_interactive(result_tx, async move {
            let (ledger, guide) = tokio::join!(
                ipc_call(
                    &bg,
                    ops::ListRecords {
                        account_id: None,
                        filter,
                        limit: 200,
                        offset: 0,
                    }
                ),
                fetch_mode_guide(&bg, crate::app::ARCHIVE_MODE, need_guide),
            );
            AsyncResult::RecordsLedger(ledger.map(|ledger| Box::new((ledger, guide))))
        });
    }
    if let Some(query) = page.pending_answer.take() {
        let list = page.answer_list;
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::RecordsAnswer(
                ipc_call(
                    &bg,
                    ops::AnswerFromRecords {
                        query,
                        account_id: None,
                        fallback: true,
                        limit: 4,
                        list,
                        offset: 0,
                        list_limit: RECORDS_ANSWER_LIST_LIMIT,
                    },
                )
                .await
                .map(Box::new),
            )
        });
    }
    if let Some(record_id) = page.pending_card.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::RecordCard(
                ipc_call(&bg, ops::GetRecord { record_id })
                    .await
                    .map(Box::new),
            )
        });
    }
    if let Some(write) = page.pending_export.take() {
        let bg = bg.clone();
        let filter = page.filter.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::RecordsExport(
                ipc_call(
                    &bg,
                    ops::ExportRecords {
                        account_id: None,
                        filter,
                        attachments_dir: None,
                        dry_run: !write,
                    },
                )
                .await
                .map(Box::new),
            )
        });
    }
    if let Some((record_id, edit)) = page.pending_fix_preview.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::RecordFixPreview(
                ipc_call(
                    &bg,
                    ops::SetRecordField {
                        record_id,
                        edit,
                        apply_to_sender: false,
                        dry_run: true,
                    },
                )
                .await
                .map(Box::new),
            )
        });
    }
    if let Some(message_id) = page.pending_file_preview.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::RecordFilePreview(
                ipc_call(
                    &bg,
                    ops::FileRecord {
                        message_id,
                        kind: None,
                        dry_run: true,
                    },
                )
                .await
                .map(Box::new),
            )
        });
    }
    if let Some(message_id) = page.pending_open.take() {
        if let Some(envelope) = app.mailbox.envelope_cache.get(&message_id).cloned() {
            app.open_record_envelope(envelope);
        } else {
            let bg = bg.clone();
            let need_body = !app.mailbox.body_cache.contains_key(&message_id);
            spawn_interactive(result_tx, async move {
                AsyncResult::RecordEnvelopeOpened(
                    fetch_envelope_and_body(&bg, message_id, need_body).await,
                )
            });
        }
    }
}

pub(crate) fn todo_undo(change: &mxr_sdk::types::TodoChangeData) -> Option<app::PendingUndo> {
    if change.dry_run || change.changed.is_empty() {
        return None;
    }
    if let Some(token) = &change.correction_undo {
        return Some(app::PendingUndo {
            action: app::UndoAction::TodoCorrection {
                todo_id: change.changed.first()?.id.clone(),
                correction_id: token.clone(),
            },
            verb_past: "Corrected".into(),
            count: 1,
            applied_at: std::time::Instant::now(),
        });
    }
    let ids: Vec<String> = change.changed.iter().map(|todo| todo.id.clone()).collect();
    let (action, verb_past) = match change.action.as_str() {
        "done" => (app::UndoAction::Todos(ids), "Ticked off"),
        "dismiss" => (app::UndoAction::Todos(ids), "Marked not a to-do"),
        "resolution_accept" => {
            let todo = change.changed.first()?;
            let resolution = todo.resolution.as_ref()?;
            return Some(app::PendingUndo {
                action: app::UndoAction::TodoResolution {
                    todo_id: todo.id.clone(),
                    suggestion_id: resolution.id.clone(),
                },
                verb_past: "Accepted resolution for".into(),
                count: 1,
                applied_at: std::time::Instant::now(),
            });
        }
        "keep" => (app::UndoAction::Catchup(ids), "Kept"),
        "let_go" => (app::UndoAction::Catchup(ids), "Let go of"),
        _ => return None,
    };
    Some(app::PendingUndo {
        action,
        verb_past: verb_past.into(),
        count: u32::try_from(change.changed.len()).unwrap_or(u32::MAX),
        applied_at: std::time::Instant::now(),
    })
}

pub(crate) fn todo_schedule_outcome(
    effect: app::MutationEffect,
    change: &mxr_sdk::types::TodoChangeData,
) -> (app::MutationEffect, Option<app::PendingUndo>) {
    let app::MutationEffect::TodoScheduled {
        todo_id,
        previous,
        status,
    } = effect
    else {
        return (effect, None);
    };
    let undo = (!change.dry_run && !change.changed.is_empty()).then(|| app::PendingUndo {
        action: app::UndoAction::TodoSchedule { todo_id, previous },
        verb_past: status.clone(),
        count: 1,
        applied_at: std::time::Instant::now(),
    });
    (app::MutationEffect::Todo(status), undo)
}

fn spawn_reading_fetches(app: &mut App, bg: &Mxr, result_tx: &mpsc::UnboundedSender<AsyncResult>) {
    if std::mem::take(&mut app.mailbox.reading_page.pending_refresh) {
        let mark_visit = std::mem::take(&mut app.mailbox.reading_page.pending_mark_visit);
        let need_guide = app.mailbox.reading_page.guide.is_none();
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            AsyncResult::ReadingEdition(
                fetch_reading_edition(&bg, mark_visit, need_guide)
                    .await
                    .map(Box::new),
            )
        });
    }
    if let Some(key) = app.reading_item_to_load() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            let result = ipc_call(
                &bg,
                ops::GetReadingItem {
                    item_key: key.clone(),
                },
            )
            .await
            .map(Box::new);
            AsyncResult::ReadingItem(key, result)
        });
    }
    if let Some((key, refresh)) = app.mailbox.reading_page.pending_fetch.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            let result = ipc_call(
                &bg,
                ops::FetchArticle {
                    item_key: key.clone(),
                    refresh,
                },
            )
            .await;
            AsyncResult::ReadingArticle(key, result)
        });
    }
    if let Some(thread_ids) = app.mailbox.reading_page.pending_let_go_preview.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            let result = ipc_call(
                &bg,
                ops::SetModeDone {
                    thread_ids: thread_ids.clone(),
                    mode: mxr_sdk::types::ModeKindData::Reading,
                    dry_run: true,
                    todo_ids: Vec::new(),
                    sender: None,
                },
            )
            .await
            .map(|replies::ModeDone { items, .. }| items);
            AsyncResult::ReadingLetGoPreview(thread_ids, result)
        });
    }
    if let Some(target) = app.mailbox.reading_page.pending_unsubscribe_preview.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            let result = ipc_call(
                &bg,
                ops::UnsubscribePurge {
                    address: target.sender_email.clone(),
                    account_id: Some(target.account_id.clone()),
                    dry_run: true,
                    archive_on_no_method: false,
                    preview_token: None,
                },
            )
            .await
            .map(Box::new);
            AsyncResult::ReadingUnsubscribePreview(target, result)
        });
    }
    if let Some(message_id) = app.mailbox.reading_page.pending_original.take() {
        let bg = bg.clone();
        spawn_interactive(result_tx, async move {
            let result = ipc_call(&bg, ops::GetBody { message_id })
                .await
                .map(|body| {
                    mxr_reader::clean(
                        body.text_plain.as_deref(),
                        body.text_html.as_deref(),
                        &mxr_reader::ReaderConfig::default(),
                    )
                    .content
                });
            AsyncResult::ReadingOriginal(result)
        });
    }
}

async fn fetch_reading_edition(
    bg: &Mxr,
    mark_visit: bool,
    need_guide: bool,
) -> Result<
    (
        mxr_sdk::types::ReadingEditionData,
        Option<mxr_sdk::types::ModeGuideData>,
    ),
    MxrError,
> {
    let (edition, guide) = tokio::join!(
        ipc_call(
            bg,
            ops::GetReadingEdition {
                account_id: None,
                mark_visit,
            },
        ),
        fetch_mode_guide(bg, crate::app::READING_MODE, need_guide),
    );
    Ok((edition?, guide))
}

#[cfg(test)]
mod undo_retry_tests {
    #[test]
    fn a_partly_failed_undo_says_how_many_to_retry() {
        assert_eq!(
            super::undo_retry_count(
                "undo: partly done: restored 3, 2 failed and can be retried with the same undo (x)"
            ),
            Some(2)
        );
        assert_eq!(super::undo_retry_count("undo: window expired"), None);
    }
}

#[cfg(test)]
mod sync_all_protocol_tests {
    use super::require_sync_all_protocol;

    #[test]
    fn global_sync_requires_current_protocol() {
        for version in 4..mxr_sdk::types::IPC_PROTOCOL_VERSION {
            let error =
                require_sync_all_protocol(version).expect_err("an older daemon cannot sync all");
            assert!(error.to_string().contains(&format!(
                "requires daemon IPC protocol {}",
                mxr_sdk::types::IPC_PROTOCOL_VERSION
            )));
            assert!(error
                .to_string()
                .contains(&format!("running daemon uses {version}")));
        }
        assert!(require_sync_all_protocol(mxr_sdk::types::IPC_PROTOCOL_VERSION).is_ok());
    }
}

fn category_preview_json(
    preview: mxr_sdk::types::RuleCategoriesPreviewData,
    form: mxr_sdk::types::RuleFormData,
) -> Result<serde_json::Value, MxrError> {
    let mut value = serde_json::to_value(&preview).map_err(|e| MxrError::Ipc(e.to_string()))?;
    value["category"] = serde_json::json!(true);
    value["form"] = serde_json::to_value(form).map_err(|e| MxrError::Ipc(e.to_string()))?;
    value["result"] =
        serde_json::json!({"matches":preview.matches,"complete":true,"notice":preview.notice});
    Ok(value)
}

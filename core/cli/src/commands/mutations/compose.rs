#![cfg_attr(
    test,
    expect(
        clippy::panic,
        clippy::unwrap_used,
        reason = "tests use panic and unwrap for direct fixture failures"
    )
)]

use crate::cli::{DraftsEditOptions, OutputFormat};
use crate::commands::daemon_response_error;
use crate::commands::{get_draft_for_account, resolve_optional_account};
use crate::ipc_client::IpcClient;
use crate::output::{jsonl, resolve_format};
use mxr_core::{AccountId, Address, Draft, DraftContent, DraftId, ReplyHeaders};
use mxr_protocol::*;
use std::collections::HashMap;
use std::path::PathBuf;

use super::helpers::parse_message_id;

pub struct ComposeOptions {
    pub to: Option<String>,
    pub cc: Option<String>,
    pub bcc: Option<String>,
    pub subject: Option<String>,
    pub body: Option<String>,
    pub body_stdin: bool,
    pub html_file: Option<PathBuf>,
    pub html_stdin: bool,
    pub text_file: Option<PathBuf>,
    pub inline: Vec<String>,
    pub signature_html: Option<PathBuf>,
    pub attach: Vec<PathBuf>,
    pub from: Option<String>,
    pub account: Option<String>,
    pub signature: Option<String>,
    pub no_signature: bool,
    pub yes: bool,
    pub draft: bool,
    pub dry_run: bool,
    pub format: Option<OutputFormat>,
}

pub async fn compose(options: ComposeOptions) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    client.capture_workspace().await?;
    let (account, from_override) = resolve_compose_sender(
        &mut client,
        options.from.as_deref(),
        options.account.as_deref(),
    )
    .await?;
    let from_seed = from_override.unwrap_or_else(|| account.email.clone());
    let stdin_or_body = read_body_input(options.body, options.body_stdin)?;
    let signature = resolve_compose_signature(
        &mut client,
        &account.account_id,
        &from_seed,
        SignatureContextData::New,
        options.signature.as_deref(),
        options.no_signature,
    )
    .await?;

    let html_args = super::compose_html::HtmlComposeArgs {
        html_file: options.html_file.clone(),
        html_stdin: options.html_stdin,
        text_file: options.text_file.clone(),
        inline: options.inline.clone(),
        signature_html: options.signature_html.clone(),
    };
    let html_input = super::compose_html::read_html_input(&html_args)?;

    let make_inline_frontmatter = || mxr_compose::frontmatter::ComposeFrontmatter {
        to: options.to.clone().unwrap_or_default(),
        cc: options.cc.clone().unwrap_or_default(),
        bcc: options.bcc.clone().unwrap_or_default(),
        subject: options.subject.clone().unwrap_or_default(),
        from: from_seed.clone(),
        attach: attachment_strings(&options.attach),
        signature: signature.as_ref().map(|signature| signature.name.clone()),
        ..Default::default()
    };

    let (frontmatter, body, draft_file) = if html_input.is_some() {
        (make_inline_frontmatter(), String::new(), None)
    } else if let Some(body) = stdin_or_body {
        (
            make_inline_frontmatter(),
            apply_signature_to_body(body, signature.as_ref()),
            None,
        )
    } else if options.dry_run {
        (
            make_inline_frontmatter(),
            apply_signature_to_body(String::new(), signature.as_ref()),
            None,
        )
    } else {
        let (path, cursor_line) = mxr_compose::create_draft_file_with_signature(
            mxr_compose::ComposeKind::New {
                to: options.to.unwrap_or_default(),
                subject: options.subject.unwrap_or_default(),
            },
            &from_seed,
            signature.as_ref(),
        )?;
        rewrite_compose_frontmatter(
            &path,
            options.cc,
            options.bcc,
            attachment_strings(&options.attach),
        )?;
        let editor = mxr_compose::editor::resolve_editor(None);
        mxr_compose::editor::spawn_editor(&editor, &path, Some(cursor_line)).await?;
        let content = std::fs::read_to_string(&path)?;
        let (frontmatter, body) = mxr_compose::frontmatter::parse_compose_file(&content)?;
        (frontmatter, body, Some(path))
    };
    let body = expand_compose_snippets(&mut client, body).await?;

    let mut draft = draft_from_frontmatter(
        account.account_id,
        mxr_core::DraftIntent::New,
        &frontmatter,
        body,
    )?;
    if let Some(html) = html_input {
        apply_html_body(&mut draft, html);
    }
    let sending = options.yes && !options.draft;
    validate_compose_draft(&frontmatter, draft.content.analysis_text(), sending)?;

    if options.dry_run {
        if client.is_paired_remote() {
            return print_remote_draft_preview(&mut client, &draft, sending, options.format).await;
        }
        let effective_from =
            resolve_effective_from(&mut client, &draft.account_id, draft.from.as_ref()).await?;
        print_draft_preview(
            Some(&client.capture_workspace().await?),
            &draft,
            &effective_from,
            sending,
            options.format,
        )?;
        return Ok(());
    }

    if sending && (client.is_paired_remote() || !draft.attachments.is_empty()) {
        draft = expect_saved_draft(client.request(Request::SaveDraft { draft }).await?)?;
    }
    if sending {
        let identity = mxr_core::SendIdentity::for_draft(&draft);
        print_send_recovery(
            &draft.account_id,
            &identity,
            &client.capture_workspace().await?,
        );
        let response = client
            .request(Request::SendDraft {
                send_identity: Some(identity),
                draft: draft.clone(),
                override_safety_token: None,
                only_if_held: false,
            })
            .await?;
        if print_waiting_response(&response, options.format.clone())? {
            return Ok(());
        }
        let receipt = expect_send_receipt(response)?;
        if let Some(path) = draft_file {
            let _ = mxr_compose::delete_draft_file(&path);
        }
        print_compose_result(
            "send",
            &draft,
            receipt
                .as_ref()
                .map(|info| info.local_message_id.to_string()),
            options.format.clone(),
            &client.capture_workspace().await?,
        )?;
        report_promises_after_send(&mut client, receipt.as_ref(), options.format).await;
    } else {
        let draft = expect_saved_draft(
            client
                .request(Request::SaveDraft {
                    draft: draft.clone(),
                })
                .await?,
        )?;
        if let Some(path) = draft_file {
            let _ = mxr_compose::delete_draft_file(&path);
        }
        print_compose_result(
            "save_draft",
            &draft,
            None,
            options.format,
            &client.capture_workspace().await?,
        )?;
    }
    Ok(())
}

/// Put an assembled HTML body onto a draft.
///
/// Shared by `compose` and `compose --check` so the check path builds the same
/// draft a save or a send would. While the two diverged, `--check` ignored the
/// HTML flags entirely and ran the safety pipeline against an empty markdown
/// draft, which reported every HTML email as safe.
///
/// Generates the `text/plain` alternative when the caller supplied none.
/// `DraftContent::analysis_text()` is honestly `""` without one, and passing
/// that to validation reported "Message body is empty" for a perfectly good
/// HTML email. The HTML itself is only read.
fn apply_html_body(draft: &mut Draft, input: super::compose_html::HtmlComposeInput) {
    let super::compose_html::HtmlComposeInput {
        html,
        text,
        inline_assets,
    } = input;

    for cid in super::compose_html::unresolved_cid_references(&html, &inline_assets) {
        eprintln!("warning: HTML references cid:{cid} but no --inline provides it");
    }

    let text = text.unwrap_or_else(|| mxr_outbound::html::generate_text_alternative(&html));
    draft.content = DraftContent::html(html, Some(text));
    draft.inline_assets = inline_assets;
}

/// Emit the outcome of a compose in whichever format the caller asked for.
///
/// Shared by `mxr compose`, `mxr reply`, `mxr reply-all` and `mxr forward` so
/// the four report an outcome identically. Reply and forward used to `println!`
/// a human line unconditionally and ignore `--format` outright, which made
/// `mxr reply --format json` emit prose.
fn print_compose_result(
    action: &str,
    draft: &Draft,
    local_message_id: Option<String>,
    format: Option<OutputFormat>,
    workspace: &mxr_protocol::ArchiveWorkspaceData,
) -> anyhow::Result<()> {
    let output = compose_result_output(action, draft, local_message_id, format.clone())?;
    if matches!(format, Some(OutputFormat::Json | OutputFormat::Jsonl)) {
        let mut value: serde_json::Value = serde_json::from_str(&output)?;
        value["expected_workspace"] = serde_json::to_value(workspace)?;
        if matches!(format, Some(OutputFormat::Json)) {
            println!("{}", serde_json::to_string_pretty(&value)?);
        } else {
            println!("{}", serde_json::to_string(&value)?);
        }
    } else {
        print!("{output}");
    }
    Ok(())
}

/// Render the outcome of a compose.
///
/// Previously this path printed a fixed human string regardless of `--format`,
/// which left external clients screen-scraping for a draft id. JSON/JSONL now
/// carry it as data; `table` keeps the original wording.
///
/// Defaults to `table` rather than going through `resolve_format`, which turns
/// a non-terminal stdout into JSON. `Draft saved: <id>` is what scripts have
/// always read from a redirected compose, reply or forward; flipping it on
/// redirect is a silent break. A caller that wants data asks with `--format`.
/// This deliberately departs from the "piped → json" rule in
/// `docs/blueprint/16-addendum.md`; the departure is one place, for all four
/// commands, rather than per command.
fn compose_result_output(
    action: &str,
    draft: &Draft,
    local_message_id: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<String> {
    let payload = serde_json::json!({
        "action": action,
        "draft_id": draft.id.as_str(),
        "revision": draft.revision,
        "account_id": draft.account_id.as_str(),
        "subject": draft.subject,
        "to": draft.to.iter().map(|a| a.email.clone()).collect::<Vec<_>>(),
        "content_kind": draft.content.kind_str(),
        "inline_count": draft.inline_assets.len() + draft.managed_attachments.iter().flatten().filter(|part| part.content_id.is_some()).count(),
        "attachment_count": file_attachment_count(draft),
        "local_message_id": local_message_id,
    });

    Ok(match format.unwrap_or(OutputFormat::Table) {
        OutputFormat::Json => format!("{}\n", serde_json::to_string_pretty(&payload)?),
        OutputFormat::Jsonl => format!("{}\n", serde_json::to_string(&payload)?),
        OutputFormat::Ids => format!("{}\n", draft.id),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["action", "draft_id", "subject"])?;
            writer.write_record([action, draft.id.as_str().as_str(), draft.subject.as_str()])?;
            String::from_utf8(writer.into_inner()?)?
        }
        OutputFormat::Table => {
            if action == "send" {
                let mut out = format!("Sent draft {}\n", draft.id);
                if let Some(id) = local_message_id {
                    out.push_str(&format!("Local message id: {id}\n"));
                }
                out
            } else if action == "update_draft" {
                format!("Draft updated: {}\n", draft.id)
            } else {
                format!(
                    "Draft saved: {}\nReview with: mxr send {} --dry-run\nThen send with --expected-revision and --operation-id from that preview.\n",
                    draft.id, draft.id
                )
            }
        }
    })
}

pub struct ReplyCommand {
    pub message_id: String,
    pub account: Option<String>,
    pub from: Option<String>,
    pub body: Option<String>,
    pub body_stdin: bool,
    pub attach: Vec<PathBuf>,
    pub signature: Option<String>,
    pub no_signature: bool,
    pub yes: bool,
    pub draft: bool,
    pub dry_run: bool,
    pub remind_after: Option<String>,
    pub format: Option<OutputFormat>,
}

pub async fn reply(command: ReplyCommand) -> anyhow::Result<()> {
    reply_inner(command, false).await
}

pub async fn reply_all(command: ReplyCommand) -> anyhow::Result<()> {
    reply_inner(command, true).await
}

async fn reply_inner(command: ReplyCommand, reply_all: bool) -> anyhow::Result<()> {
    let ReplyCommand {
        message_id,
        account,
        from,
        body,
        body_stdin,
        attach,
        signature,
        no_signature,
        yes,
        draft,
        dry_run,
        remind_after,
        format,
    } = command;
    let id = parse_message_id(&message_id)?;
    let mut client = IpcClient::connect().await?;
    client.capture_workspace().await?;
    let explicit_account = resolve_optional_account(&mut client, account.as_deref()).await?;

    let resp = client
        .request(Request::PrepareReply {
            message_id: id,
            reply_all,
        })
        .await?;
    let ctx = match resp {
        Response::Ok {
            data: ResponseData::ReplyContext { context },
        } => context,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    };
    if explicit_account
        .as_ref()
        .is_some_and(|account_id| ctx.account_id != *account_id)
    {
        anyhow::bail!("Message {message_id} belongs to a different account");
    }

    let kind = mxr_compose::ComposeKind::Reply {
        reply_all,
        in_reply_to: ctx.in_reply_to.clone(),
        references: ctx.references.clone(),
        thread_id: ctx.thread_id.clone(),
        to: ctx.reply_to.clone(),
        cc: if reply_all {
            ctx.cc.clone()
        } else {
            String::new()
        },
        subject: ctx.subject.clone(),
        thread_context: ctx.thread_context.clone(),
    };

    let effective_from = from_override_or(from.as_deref(), &ctx.from);
    let stdin_or_body = read_body_input(body, body_stdin)?;
    let signature = resolve_compose_signature(
        &mut client,
        &ctx.account_id,
        &effective_from,
        SignatureContextData::Reply,
        signature.as_deref(),
        no_signature,
    )
    .await?;
    let (frontmatter, body_text, draft_file) = build_compose_draft(
        kind,
        &effective_from,
        stdin_or_body,
        dry_run,
        signature.as_ref(),
        attachment_strings(&attach),
    )
    .await?;

    finalize_compose(
        &mut client,
        FinalizeCompose {
            account_id: ctx.account_id,
            intent: if reply_all {
                mxr_core::DraftIntent::ReplyAll
            } else {
                mxr_core::DraftIntent::Reply
            },
            frontmatter,
            body: body_text,
            draft_file,
            yes,
            draft,
            dry_run,
            remind_after,
            format,
        },
    )
    .await
}

pub struct ForwardCommand {
    pub message_id: String,
    pub account: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub body: Option<String>,
    pub body_stdin: bool,
    pub attach: Vec<PathBuf>,
    pub signature: Option<String>,
    pub no_signature: bool,
    pub yes: bool,
    pub draft: bool,
    pub dry_run: bool,
    pub format: Option<OutputFormat>,
}

pub async fn forward(command: ForwardCommand) -> anyhow::Result<()> {
    let ForwardCommand {
        message_id,
        account,
        from,
        to,
        body,
        body_stdin,
        attach,
        signature,
        no_signature,
        yes,
        draft,
        dry_run,
        format,
    } = command;
    let id = parse_message_id(&message_id)?;
    let mut client = IpcClient::connect().await?;
    client.capture_workspace().await?;
    let explicit_account = resolve_optional_account(&mut client, account.as_deref()).await?;

    let resp = client
        .request(Request::PrepareForward { message_id: id })
        .await?;
    let ctx = match resp {
        Response::Ok {
            data: ResponseData::ForwardContext { context },
        } => context,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    };
    if explicit_account
        .as_ref()
        .is_some_and(|account_id| ctx.account_id != *account_id)
    {
        anyhow::bail!("Message {message_id} belongs to a different account");
    }

    let kind = mxr_compose::ComposeKind::Forward {
        subject: ctx.subject.clone(),
        original_context: ctx.forwarded_content.clone(),
        source: Some(ctx.source.ok_or_else(|| {
            anyhow::anyhow!(
                "Daemon cannot prepare complete forwards; upgrade and restart the daemon"
            )
        })?),
    };

    let effective_from = from_override_or(from.as_deref(), &ctx.from);
    let stdin_or_body = read_body_input(body, body_stdin)?;
    let signature = resolve_compose_signature(
        &mut client,
        &ctx.account_id,
        &effective_from,
        SignatureContextData::Reply,
        signature.as_deref(),
        no_signature,
    )
    .await?;
    let (mut frontmatter, body_text, draft_file) = build_compose_draft(
        kind,
        &effective_from,
        stdin_or_body,
        dry_run,
        signature.as_ref(),
        attachment_strings(&attach),
    )
    .await?;

    if let Some(to_val) = to {
        if !to_val.trim().is_empty() {
            frontmatter.to = to_val;
        }
    }

    finalize_compose(
        &mut client,
        FinalizeCompose {
            account_id: ctx.account_id,
            intent: mxr_core::DraftIntent::Forward,
            frontmatter,
            body: body_text,
            draft_file,
            yes,
            draft,
            dry_run,
            remind_after: None,
            format,
        },
    )
    .await
}

async fn build_compose_draft(
    kind: mxr_compose::ComposeKind,
    from_email: &str,
    stdin_or_body: Option<String>,
    dry_run: bool,
    signature: Option<&mxr_compose::ComposeSignature>,
    attach: Vec<String>,
) -> anyhow::Result<(
    mxr_compose::frontmatter::ComposeFrontmatter,
    String,
    Option<PathBuf>,
)> {
    if let Some(body) = stdin_or_body {
        let forwarding = matches!(kind, mxr_compose::ComposeKind::Forward { .. });
        let (mut frontmatter, seeded_body) = mxr_compose::seed_compose_with_signature(
            kind,
            from_email,
            if forwarding { None } else { signature },
        )?;
        if !attach.is_empty() {
            frontmatter.attach.extend(attach);
        }
        let body = apply_signature_to_body(body, signature);
        let body = if forwarding {
            format!("{body}\n\n{seeded_body}")
        } else {
            body
        };
        return Ok((frontmatter, body, None));
    }

    if dry_run {
        let (mut frontmatter, body) =
            mxr_compose::seed_compose_with_signature(kind, from_email, signature)?;
        if !attach.is_empty() {
            frontmatter.attach.extend(attach);
        }
        return Ok((frontmatter, body, None));
    }

    let (path, cursor_line) =
        mxr_compose::create_draft_file_with_signature(kind, from_email, signature)?;
    rewrite_compose_frontmatter(&path, None, None, attach)?;
    let editor = mxr_compose::editor::resolve_editor(None);
    mxr_compose::editor::spawn_editor(&editor, &path, Some(cursor_line)).await?;
    let content = std::fs::read_to_string(&path)?;
    let (frontmatter, body) = mxr_compose::frontmatter::parse_compose_file(&content)?;
    Ok((frontmatter, body, Some(path)))
}

struct FinalizeCompose {
    account_id: AccountId,
    intent: mxr_core::DraftIntent,
    frontmatter: mxr_compose::frontmatter::ComposeFrontmatter,
    body: String,
    draft_file: Option<PathBuf>,
    yes: bool,
    draft: bool,
    dry_run: bool,
    remind_after: Option<String>,
    format: Option<OutputFormat>,
}

async fn finalize_compose(client: &mut IpcClient, compose: FinalizeCompose) -> anyhow::Result<()> {
    let FinalizeCompose {
        account_id,
        intent,
        frontmatter,
        body,
        draft_file,
        yes,
        draft,
        dry_run,
        remind_after,
        format,
    } = compose;
    let sending = yes && !draft;

    let snippet_ctx = snippet_context_from_frontmatter(&frontmatter);
    let body = if let Some(source) = &frontmatter.forward_source {
        let intro = mxr_compose::forward::introduction(source, &body)?;
        let intro =
            expand_compose_snippets_with_context(client, intro.to_string(), Some(&snippet_ctx))
                .await?;
        if intro.is_empty() {
            source.content.analysis_text().to_string()
        } else {
            format!("{intro}\n\n{}", source.content.analysis_text())
        }
    } else {
        expand_compose_snippets_with_context(client, body, Some(&snippet_ctx)).await?
    };
    let mut outgoing = draft_from_frontmatter(account_id, intent, &frontmatter, body)?;
    validate_compose_draft(&frontmatter, outgoing.content.analysis_text(), sending)?;

    if dry_run {
        if client.is_paired_remote() || outgoing.intent == mxr_core::DraftIntent::Forward {
            return print_remote_draft_preview(client, &outgoing, sending, format).await;
        }
        let effective_from =
            resolve_effective_from(client, &outgoing.account_id, outgoing.from.as_ref()).await?;
        print_draft_preview(
            Some(&client.capture_workspace().await?),
            &outgoing,
            &effective_from,
            sending,
            format,
        )?;
        return Ok(());
    }

    if !sending && remind_after.is_some() {
        anyhow::bail!("--remind-after requires --yes; saved drafts can be sent later with `mxr send <draft-id> --expected-revision <reviewed-revision> --expected-workspace '<owner-json>' --remind-after <time>`");
    }
    let remind_at = parse_remind_after(remind_after.as_deref(), chrono::Utc::now())?;

    if sending && (client.is_paired_remote() || !outgoing.attachments.is_empty()) {
        outgoing = expect_saved_draft(
            client
                .request(Request::SaveDraft { draft: outgoing })
                .await?,
        )?;
    }
    if sending {
        let identity = mxr_core::SendIdentity::for_draft(&outgoing);
        print_send_recovery(
            &outgoing.account_id,
            &identity,
            &client.capture_workspace().await?,
        );
        let response = client
            .request(Request::SendDraft {
                send_identity: Some(identity),
                draft: outgoing.clone(),
                override_safety_token: None,
                only_if_held: false,
            })
            .await?;
        if print_waiting_response(&response, format.clone())? {
            return Ok(());
        }
        let receipt = expect_send_receipt(response)?;
        set_auto_reminder_after_send(client, receipt.as_ref(), remind_at).await?;
        if let Some(path) = draft_file {
            let _ = mxr_compose::delete_draft_file(&path);
        }
        print_compose_result(
            "send",
            &outgoing,
            receipt
                .as_ref()
                .map(|info| info.local_message_id.to_string()),
            format.clone(),
            &client.capture_workspace().await?,
        )?;
        report_promises_after_send(client, receipt.as_ref(), format).await;
    } else {
        let outgoing = expect_saved_draft(
            client
                .request(Request::SaveDraft {
                    draft: outgoing.clone(),
                })
                .await?,
        )?;
        if let Some(path) = draft_file {
            let _ = mxr_compose::delete_draft_file(&path);
        }
        print_compose_result(
            "save_draft",
            &outgoing,
            None,
            format,
            &client.capture_workspace().await?,
        )?;
    }
    Ok(())
}

pub async fn drafts(account: Option<String>, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let resp = client.request(Request::ListDrafts).await?;
    match resp {
        Response::Ok {
            data: ResponseData::Drafts { drafts },
        } => {
            let drafts = filter_drafts_by_account(drafts, account_id.as_ref());
            let sync_by_id: std::collections::HashMap<DraftId, mxr_core::DraftSyncInfo> =
                match client
                    .request(Request::ListDraftSyncStatuses {
                        account_id: account_id.clone(),
                    })
                    .await
                {
                    Ok(Response::Ok {
                        data: ResponseData::DraftSyncStatuses { statuses },
                    }) => statuses
                        .into_iter()
                        .map(|status| (status.draft_id.clone(), status))
                        .collect(),
                    Ok(Response::Error { message, kind, .. }) => {
                        return Err(crate::commands::daemon_response_error(message, kind));
                    }
                    Ok(_) => anyhow::bail!("Unexpected response listing draft sync statuses"),
                    Err(error) => return Err(error),
                };
            match resolve_format(format) {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&drafts)?),
                OutputFormat::Jsonl => println!("{}", jsonl(&drafts)?),
                OutputFormat::Csv => {
                    let mut writer = csv::Writer::from_writer(Vec::new());
                    writer.write_record([
                        "draft_id",
                        "account_id",
                        "subject",
                        "sync_state",
                        "updated_at",
                    ])?;
                    for draft in &drafts {
                        let state = sync_by_id
                            .get(&draft.id)
                            .map_or("local_only", |info| info.state.as_db_str());
                        writer.write_record(vec![
                            draft.id.as_str(),
                            draft.account_id.as_str(),
                            draft.subject.clone(),
                            state.to_string(),
                            draft.updated_at.to_rfc3339(),
                        ])?;
                    }
                    println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
                }
                OutputFormat::Ids => {
                    for draft in &drafts {
                        println!("{}", draft.id);
                    }
                }
                OutputFormat::Table => {
                    if drafts.is_empty() {
                        println!("No drafts");
                    } else {
                        for d in &drafts {
                            let badge = sync_by_id
                                .get(&d.id)
                                .map(|info| format!(" [{}]", info.state.as_db_str()))
                                .unwrap_or_default();
                            println!("  {}{} — {}", d.id, badge, d.subject);
                        }
                    }
                }
            }
        }
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
    Ok(())
}

pub async fn drafts_reply(
    message_id: String,
    reply_all: bool,
    dry_run: bool,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    client.capture_workspace().await?;
    let explicit_account = resolve_optional_account(&mut client, account.as_deref()).await?;
    let message_id = parse_message_id(&message_id)?;
    let envelope = match client
        .request(Request::GetEnvelope {
            message_id: message_id.clone(),
        })
        .await?
    {
        Response::Ok {
            data: ResponseData::Envelope { envelope },
        } => envelope,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response reading reply source"),
    };
    if explicit_account
        .as_ref()
        .is_some_and(|account_id| *account_id != envelope.account_id)
    {
        anyhow::bail!("Message {message_id} belongs to a different account");
    }
    let response = client
        .request(Request::EnsureReplyDraft {
            message_id,
            reply_all,
            dry_run,
        })
        .await?;
    let draft = match response {
        Response::Ok {
            data: ResponseData::Draft { draft },
        } => draft,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response ensuring reply draft"),
    };
    print_reply_draft(&draft, format, dry_run)
}

pub async fn drafts_audience(
    draft_id: String,
    reply_all: bool,
    expected_revision: i64,
    dry_run: bool,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let draft_id = draft_id.parse::<DraftId>()?;
    let mut client = IpcClient::connect().await?;
    client.capture_workspace().await?;
    let explicit_account = resolve_optional_account(&mut client, account.as_deref()).await?;
    let existing = match client
        .request(Request::GetDraft {
            draft_id: draft_id.clone(),
        })
        .await?
    {
        Response::Ok {
            data: ResponseData::Draft { draft },
        } => draft,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response reading reply draft"),
    };
    if explicit_account
        .as_ref()
        .is_some_and(|account_id| *account_id != existing.account_id)
    {
        anyhow::bail!("Draft belongs to a different account");
    }
    let response = client
        .request(Request::SetReplyDraftAudience {
            draft_id,
            reply_all,
            expected_revision,
            dry_run,
        })
        .await?;
    let draft = match response {
        Response::Ok {
            data: ResponseData::Draft { draft },
        } => draft,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response changing reply audience"),
    };
    if explicit_account
        .as_ref()
        .is_some_and(|account_id| *account_id != draft.account_id)
    {
        anyhow::bail!("Draft belongs to a different account");
    }
    print_reply_draft(&draft, format, dry_run)
}

fn print_reply_draft(
    draft: &Draft,
    format: Option<OutputFormat>,
    dry_run: bool,
) -> anyhow::Result<()> {
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(draft)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(draft)?),
        OutputFormat::Ids => println!("{}", draft.id),
        OutputFormat::Csv => println!("{}", reply_draft_csv(draft)?.trim_end()),
        OutputFormat::Table => println!(
            "{}{} — {} (revision {})",
            if dry_run { "Preview: " } else { "" },
            draft.id,
            draft.subject,
            draft.revision.unwrap_or_default()
        ),
    }
    Ok(())
}

fn reply_draft_csv(draft: &Draft) -> anyhow::Result<String> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    writer.write_record(["draft_id", "account_id", "subject", "revision", "intent"])?;
    writer.write_record([
        draft.id.as_str().as_str(),
        draft.account_id.as_str().as_str(),
        &draft.subject,
        &draft
            .revision
            .map(|value| value.to_string())
            .unwrap_or_default(),
        draft.intent.as_db_str(),
    ])?;
    Ok(String::from_utf8(writer.into_inner()?)?)
}

fn filter_drafts_by_account(drafts: Vec<Draft>, account_id: Option<&AccountId>) -> Vec<Draft> {
    drafts
        .into_iter()
        .filter(|draft| account_id.is_none_or(|account_id| draft.account_id == *account_id))
        .collect()
}

/// CLI surface for `mxr drafts scheduled`: what is going out later.
/// Account scoping happens in the daemon so JSON consumers see exactly
/// the rows the flusher will pick up.
pub async fn drafts_scheduled(
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let sends = match client
        .request(Request::ListScheduledSends { account_id })
        .await?
    {
        Response::Ok {
            data: ResponseData::ScheduledSends { sends },
        } => sends,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    };
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&sends)?),
        OutputFormat::Jsonl => println!("{}", jsonl(&sends)?),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "draft_id",
                "account_id",
                "send_at",
                "subject",
                "to",
                "last_attempt_outcome",
            ])?;
            for send in &sends {
                writer.write_record(vec![
                    send.draft_id.as_str(),
                    send.account_id.as_str(),
                    send.send_at.to_rfc3339(),
                    send.subject.clone(),
                    format_recipient_emails(&send.to),
                    send.last_attempt_outcome.clone().unwrap_or_default(),
                ])?;
            }
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => {
            for send in &sends {
                println!("{}", send.draft_id);
            }
        }
        OutputFormat::Table => {
            if sends.is_empty() {
                println!("No scheduled sends");
            } else {
                for send in &sends {
                    let when = send
                        .send_at
                        .with_timezone(&chrono::Local)
                        .format("%a %b %e %H:%M");
                    let retry = send
                        .last_attempt_outcome
                        .as_deref()
                        .map(|outcome| format!(" (previous attempt: {outcome})"))
                        .unwrap_or_default();
                    println!(
                        "  {} — {when} — {} → {}{retry}",
                        send.draft_id,
                        send.subject,
                        format_recipient_emails(&send.to)
                    );
                }
            }
        }
    }
    Ok(())
}

fn format_recipient_emails(addresses: &[Address]) -> String {
    addresses
        .iter()
        .map(|address| address.email.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// CLI surface for `mxr drafts recover`. Surfaces drafts the daemon
/// believes are orphaned mid-send (status `'sending'` with stale
/// activity) so the user can decide between resume and discard.
pub async fn drafts_recover(
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let resp = client.request(Request::ListOrphanedDrafts).await?;
    let drafts = match resp {
        Response::Ok {
            data: ResponseData::Drafts { drafts },
        } => filter_drafts_by_account(drafts, account_id.as_ref()),
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    };
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&drafts)?),
        OutputFormat::Jsonl => println!("{}", jsonl(&drafts)?),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["draft_id", "account_id", "subject", "updated_at"])?;
            for draft in &drafts {
                writer.write_record(vec![
                    draft.id.as_str(),
                    draft.account_id.as_str(),
                    draft.subject.clone(),
                    draft.updated_at.to_rfc3339(),
                ])?;
            }
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => {
            for draft in &drafts {
                println!("{}", draft.id);
            }
        }
        OutputFormat::Table => {
            if drafts.is_empty() {
                println!("No orphaned drafts");
            } else {
                println!("{} orphaned draft(s):", drafts.len());
                for d in &drafts {
                    println!("  {} — {}", d.id, d.subject);
                }
                println!();
                println!("Check the durable outcome: mxr send-outcome 'draft:<draft-id>' --account <account-id>. Do not resend an uncertain send.");
                println!(
                    "After resolving it, preview deletion: mxr drafts delete <draft-id> --dry-run"
                );
            }
        }
    }
    Ok(())
}

/// Compatibility surface; unresolved send outcomes cannot be reset for retry.
pub async fn drafts_resume(draft_id: String, account: Option<String>) -> anyhow::Result<()> {
    let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    get_draft_for_account(&mut client, &parsed, account_id.as_ref()).await?;
    let resp = client
        .request(Request::ResetOrphanedDraft {
            draft_id: parsed.clone(),
        })
        .await?;
    match resp {
        Response::Ok {
            data: ResponseData::Ack,
        } => {
            println!("Draft {parsed} has no unresolved send claim. Review with `mxr send {parsed} --dry-run`, then supply that preview's --expected-revision.");
            Ok(())
        }
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
}

/// CLI surface for `mxr drafts delete <id>` (`discard` is a compatibility
/// alias). Resolves the same draft for preview and deletion.
pub async fn drafts_discard(
    draft_id: String,
    account: Option<String>,
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let draft = get_draft_for_account(&mut client, &parsed, account_id.as_ref()).await?;
    if dry_run {
        return print_draft_delete_result(&draft, true, format);
    }
    let resp = client
        .request(Request::DeleteDraft {
            expected_revision: draft.revision,
            draft_id: parsed.clone(),
        })
        .await?;
    match resp {
        Response::Ok {
            data: ResponseData::Ack,
        } => print_draft_delete_result(&draft, false, format),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
}

fn print_draft_delete_result(
    draft: &Draft,
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let payload = serde_json::json!({
        "action": "delete_draft",
        "dry_run": dry_run,
        "deleted": !dry_run,
        "draft_id": draft.id,
        "revision": draft.revision,
        "operation_id": mxr_core::SendIdentity::for_draft(draft).operation_id,
        "account_id": draft.account_id,
        "subject": draft.subject,
        "to": draft.to.iter().map(|address| &address.email).collect::<Vec<_>>(),
    });
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&payload)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(&payload)?),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["action", "dry_run", "deleted", "draft_id", "subject"])?;
            writer.write_record(vec![
                "delete_draft".to_string(),
                dry_run.to_string(),
                (!dry_run).to_string(),
                draft.id.to_string(),
                draft.subject.clone(),
            ])?;
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => println!("{}", draft.id),
        OutputFormat::Table => {
            if dry_run {
                println!("Would delete draft {} — {}", draft.id, draft.subject);
            } else {
                println!("Deleted draft {}", draft.id);
            }
        }
    }
    Ok(())
}

/// Link one local draft to a provider mailbox while preserving its local row.
/// The daemon retains the provider draft id, so later calls update in place.
pub async fn drafts_push(
    draft_id: String,
    account: Option<String>,
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let selected_account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let draft = get_draft_for_account(&mut client, &parsed, selected_account_id.as_ref()).await?;
    let provider = server_draft_provider(&mut client, &draft.account_id).await?;
    if dry_run {
        return print_draft_push_result(&draft, &provider, true, format);
    }

    expect_ack(
        client
            .request(Request::SaveDraftToServer {
                draft: draft.clone(),
            })
            .await?,
    )?;
    print_draft_push_result(&draft, &provider, false, format)
}

pub async fn drafts_sync_status(
    draft_id: Option<String>,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let statuses = if let Some(draft_id) = draft_id {
        let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
        let status = crate::commands::expect_response(
            client
                .request(Request::GetDraftSyncStatus { draft_id: parsed })
                .await?,
            |response| match response {
                Response::Ok {
                    data: ResponseData::DraftSyncStatus { status },
                } => Some(status),
                _ => None,
            },
        )?;
        if account_id.is_some_and(|aid| status.account_id != aid) {
            anyhow::bail!("Draft belongs to a different account");
        }
        vec![status]
    } else {
        crate::commands::expect_response(
            client
                .request(Request::ListDraftSyncStatuses { account_id })
                .await?,
            |response| match response {
                Response::Ok {
                    data: ResponseData::DraftSyncStatuses { statuses },
                } => Some(statuses),
                _ => None,
            },
        )?
    };
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&statuses)?),
        OutputFormat::Jsonl => println!("{}", jsonl(&statuses)?),
        OutputFormat::Ids => {
            for status in &statuses {
                println!("{}", status.draft_id);
            }
        }
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "draft_id",
                "account_id",
                "state",
                "provider_draft_id",
                "sync_error",
            ])?;
            for status in &statuses {
                writer.write_record(vec![
                    status.draft_id.as_str(),
                    status.account_id.as_str(),
                    status.state.as_db_str().to_string(),
                    status.provider_draft_id.clone().unwrap_or_default(),
                    status.sync_error.clone().unwrap_or_default(),
                ])?;
            }
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Table => {
            if statuses.is_empty() {
                println!("No drafts");
            } else {
                for status in &statuses {
                    let detail = if let Some(error) = status.sync_error.as_deref() {
                        format!(" — {error}")
                    } else if let Some(conflict) = status.conflict.as_ref() {
                        if conflict.remote_sent {
                            " — conflict: remote copy was sent".to_string()
                        } else if conflict.remote_deleted {
                            " — conflict: remote copy was deleted".to_string()
                        } else {
                            " — conflict: both local and remote edited".to_string()
                        }
                    } else {
                        String::new()
                    };
                    println!(
                        "  {} [{}]{detail}",
                        status.draft_id,
                        status.state.as_db_str()
                    );
                }
            }
        }
    }
    Ok(())
}

pub async fn drafts_retry(
    draft_id: String,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let selected_account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let _ = get_draft_for_account(&mut client, &parsed, selected_account_id.as_ref()).await?;
    let status = crate::commands::expect_response(
        client
            .request(Request::RetryDraftSync { draft_id: parsed })
            .await?,
        |response| match response {
            Response::Ok {
                data: ResponseData::DraftSyncStatus { status },
            } => Some(status),
            _ => None,
        },
    )?;
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&status)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(&status)?),
        OutputFormat::Ids => println!("{}", status.draft_id),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["draft_id", "state", "provider_draft_id"])?;
            writer.write_record(vec![
                status.draft_id.as_str(),
                status.state.as_db_str().to_string(),
                status.provider_draft_id.clone().unwrap_or_default(),
            ])?;
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Table => {
            println!(
                "Draft {} is now {}",
                status.draft_id,
                status.state.as_db_str()
            );
        }
    }
    Ok(())
}

pub async fn drafts_resolve(
    draft_id: String,
    keep_local: bool,
    expected_revision: Option<i64>,
    dry_run: bool,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let selected_account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let draft = get_draft_for_account(&mut client, &parsed, selected_account_id.as_ref()).await?;
    let resolution = if keep_local {
        mxr_core::DraftConflictResolution::KeepLocal
    } else {
        mxr_core::DraftConflictResolution::KeepRemote
    };
    let expected = if dry_run {
        expected_revision.or(draft.revision)
    } else {
        Some(expected_revision.ok_or_else(|| {
            anyhow::anyhow!(
                "--expected-revision is required to confirm conflict resolution; run with --dry-run first"
            )
        })?)
    };
    if dry_run {
        let status = crate::commands::expect_response(
            client
                .request(Request::GetDraftSyncStatus {
                    draft_id: parsed.clone(),
                })
                .await?,
            |response| match response {
                Response::Ok {
                    data: ResponseData::DraftSyncStatus { status },
                } => Some(status),
                _ => None,
            },
        )?;
        let payload = serde_json::json!({
            "action": "resolve_draft_conflict",
            "dry_run": true,
            "draft_id": draft.id,
            "revision": expected,
            "resolution": resolution,
            "sync_status": status,
        });
        match resolve_format(format) {
            OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&payload)?),
            OutputFormat::Jsonl => println!("{}", serde_json::to_string(&payload)?),
            OutputFormat::Ids => println!("{}", draft.id),
            OutputFormat::Csv => println!(
                "action,dry_run,draft_id\nresolve_draft_conflict,true,{}",
                draft.id
            ),
            OutputFormat::Table => println!(
                "Would resolve conflict on draft {} with {}",
                draft.id,
                if keep_local {
                    "keep-local"
                } else {
                    "keep-remote"
                }
            ),
        }
        return Ok(());
    }
    let resp = client
        .request(Request::ResolveDraftConflict {
            draft_id: parsed.clone(),
            resolution,
            expected_revision: expected,
        })
        .await?;
    match resp {
        Response::Ok {
            data: ResponseData::Draft { draft },
        } => {
            match resolve_format(format) {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&draft)?),
                OutputFormat::Jsonl => println!("{}", serde_json::to_string(&draft)?),
                OutputFormat::Ids => println!("{}", draft.id),
                OutputFormat::Csv => println!(
                    "draft_id,revision\n{},{}",
                    draft.id,
                    draft.revision.unwrap_or_default()
                ),
                OutputFormat::Table => println!("Resolved conflict on draft {}", draft.id),
            }
            Ok(())
        }
        Response::Ok {
            data: ResponseData::Ack,
        } => {
            match resolve_format(format) {
                OutputFormat::Json => println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({"resolved": true, "deleted": true, "draft_id": parsed})
                    )?
                ),
                OutputFormat::Jsonl => println!(
                    "{}",
                    serde_json::to_string(
                        &serde_json::json!({"resolved": true, "deleted": true, "draft_id": parsed})
                    )?
                ),
                OutputFormat::Ids => println!("{parsed}"),
                OutputFormat::Csv => println!("draft_id,deleted\n{parsed},true"),
                OutputFormat::Table => {
                    println!("Resolved conflict on draft {parsed} (accepted remote deletion)");
                }
            }
            Ok(())
        }
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response resolving draft conflict"),
    }
}

async fn server_draft_provider(
    client: &mut IpcClient,
    account_id: &AccountId,
) -> anyhow::Result<String> {
    let accounts = crate::commands::expect_response(
        client.request(Request::ListAccounts).await?,
        |response| match response {
            Response::Ok {
                data: ResponseData::Accounts { accounts },
            } => Some(accounts),
            _ => None,
        },
    )?;
    let account = accounts
        .into_iter()
        .find(|account| &account.account_id == account_id)
        .ok_or_else(|| anyhow::anyhow!("Account {account_id} not found"))?;
    if !account.capabilities.supports_server_drafts {
        anyhow::bail!(
            "Account '{}' ({}) does not support provider drafts; the local draft was not changed",
            account.name,
            account.provider_kind
        );
    }
    Ok(account.provider_kind)
}

fn print_draft_push_result(
    draft: &Draft,
    provider: &str,
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let payload = serde_json::json!({
        "action": "copy_draft_to_provider",
        "sync_mode": "create_or_update",
        "dry_run": dry_run,
        "copied": !dry_run,
        "draft_id": draft.id,
        "revision": draft.revision,
        "operation_id": mxr_core::SendIdentity::for_draft(draft).operation_id,
        "account_id": draft.account_id,
        "provider": provider,
        "subject": draft.subject,
        "to": draft.to.iter().map(|address| &address.email).collect::<Vec<_>>(),
    });
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&payload)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(&payload)?),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "action", "dry_run", "copied", "draft_id", "provider", "subject",
            ])?;
            writer.write_record(vec![
                "copy_draft_to_provider".to_string(),
                dry_run.to_string(),
                (!dry_run).to_string(),
                draft.id.to_string(),
                provider.to_string(),
                draft.subject.clone(),
            ])?;
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => println!("{}", draft.id),
        OutputFormat::Table => {
            if dry_run {
                println!(
                    "Would sync local draft {} — {} with {provider}",
                    draft.id, draft.subject
                );
            } else {
                println!(
                    "Synced local draft {} with {provider}; future edits update the same provider draft",
                    draft.id
                );
            }
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
struct DraftPatch {
    to: Option<String>,
    cc: Option<String>,
    bcc: Option<String>,
    subject: Option<String>,
    body: Option<String>,
    from: Option<String>,
    attach: Vec<PathBuf>,
}

fn apply_non_interactive_draft_patch(
    existing: &Draft,
    patch: DraftPatch,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<Draft> {
    let mut draft = existing.clone();

    if let Some(to) = patch.to {
        draft.to = if to.is_empty() {
            Vec::new()
        } else {
            mxr_compose::parse_strict_address_list("to", &to).map_err(anyhow::Error::msg)?
        };
    }
    if let Some(cc) = patch.cc {
        draft.cc = if cc.is_empty() {
            Vec::new()
        } else {
            mxr_compose::parse_strict_address_list("cc", &cc).map_err(anyhow::Error::msg)?
        };
    }
    if let Some(bcc) = patch.bcc {
        draft.bcc = if bcc.is_empty() {
            Vec::new()
        } else {
            mxr_compose::parse_strict_address_list("bcc", &bcc).map_err(anyhow::Error::msg)?
        };
    }
    if let Some(from) = patch.from {
        draft.from = mxr_compose::draft_codec::parse_from_field(&from)?;
    }
    if let Some(subject) = patch.subject {
        if mxr_compose::contains_header_control_chars(&subject) {
            anyhow::bail!("Subject contains forbidden control characters");
        }
        draft.subject = subject;
    }
    if let Some(body) = patch.body {
        if matches!(draft.content, DraftContent::Html { .. }) {
            anyhow::bail!(
                "Cannot overwrite an HTML draft body with --body or --body-stdin; edit the HTML draft instead"
            );
        }
        draft.content = DraftContent::markdown(body);
    }
    if !patch.attach.is_empty() {
        draft.attachments.extend(patch.attach);
    }
    draft.updated_at = updated_at;

    let frontmatter = mxr_compose::draft_codec::frontmatter_from_draft(&draft, "");
    let issues = mxr_compose::validate_draft_for_save(&frontmatter, draft.content.analysis_text());
    if let Some(error) = issues
        .iter()
        .find(|issue| issue.is_error())
        .map(ToString::to_string)
    {
        anyhow::bail!("Draft validation failed: {error}");
    }

    Ok(draft)
}

/// CLI surface for `mxr drafts edit <id>`. Opens an existing stored draft
/// in `$EDITOR` when no field flags are supplied, or patches only the
/// supplied fields non-interactively, re-saving in place under the same
/// `DraftId`.
pub async fn drafts_edit(options: DraftsEditOptions) -> anyhow::Result<()> {
    if options.is_non_interactive() {
        return drafts_edit_non_interactive(options).await;
    }
    drafts_edit_interactive(options.draft_id, options.account).await
}

async fn drafts_edit_non_interactive(options: DraftsEditOptions) -> anyhow::Result<()> {
    let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&options.draft_id)?);
    let mut client = IpcClient::connect().await?;
    client.capture_workspace().await?;
    let account_id = resolve_optional_account(&mut client, options.account.as_deref()).await?;

    let draft = crate::commands::expect_response(
        client
            .request(Request::GetDraft {
                draft_id: parsed.clone(),
            })
            .await?,
        |response| match response {
            Response::Ok {
                data: ResponseData::Draft { draft },
            } => Some(draft),
            _ => None,
        },
    )?;
    if account_id.is_some_and(|account_id| draft.account_id != account_id) {
        anyhow::bail!("Draft {parsed} belongs to a different account");
    }
    if draft.revision.is_none() {
        anyhow::bail!("Daemon does not support durable draft revisions; upgrade before editing");
    }
    if (options.body.is_some() || options.body_stdin)
        && matches!(draft.content, DraftContent::Html { .. })
    {
        anyhow::bail!(
            "Cannot overwrite an HTML draft body with --body or --body-stdin; edit the HTML draft instead"
        );
    }

    let body = read_body_input(options.body, options.body_stdin)?;
    let patched = apply_non_interactive_draft_patch(
        &draft,
        DraftPatch {
            to: options.to,
            cc: options.cc,
            bcc: options.bcc,
            subject: options.subject,
            body,
            from: options.from,
            attach: options.attach,
        },
        chrono::Utc::now(),
    )?;
    let frontmatter = mxr_compose::draft_codec::frontmatter_from_draft(&patched, "");
    validate_compose_draft(&frontmatter, patched.content.analysis_text(), false)?;

    if options.dry_run {
        if client.is_paired_remote() || patched.intent == mxr_core::DraftIntent::Forward {
            return print_remote_draft_preview(&mut client, &patched, false, options.format).await;
        }
        let effective_from =
            resolve_effective_from(&mut client, &patched.account_id, patched.from.as_ref()).await?;
        print_draft_preview(
            Some(&client.capture_workspace().await?),
            &patched,
            &effective_from,
            false,
            options.format,
        )?;
        return Ok(());
    }

    let updated = expect_saved_draft(
        client
            .request(Request::UpdateDraft { draft: patched })
            .await?,
    )?;
    print_compose_result(
        "update_draft",
        &updated,
        None,
        options.format,
        &client.capture_workspace().await?,
    )
}

async fn drafts_edit_interactive(draft_id: String, account: Option<String>) -> anyhow::Result<()> {
    let parsed = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;

    let draft = crate::commands::expect_response(
        client
            .request(Request::GetDraft {
                draft_id: parsed.clone(),
            })
            .await?,
        |response| match response {
            Response::Ok {
                data: ResponseData::Draft { draft },
            } => Some(draft),
            _ => None,
        },
    )?;
    if account_id.is_some_and(|account_id| draft.account_id != account_id) {
        anyhow::bail!("Draft {parsed} belongs to a different account");
    }

    if draft.revision.is_none() {
        anyhow::bail!("Daemon does not support durable draft revisions; upgrade before editing");
    }
    let from = resolve_account_email(&mut client, &draft.account_id).await?;

    let content = mxr_compose::draft_codec::draft_to_compose_file(&draft, &from)?;
    let path = mxr_compose::private_tmp::private_scratch_dir()?.join(format!(
        "mxr-draft-edit-{}-{}.md",
        draft.id,
        uuid::Uuid::new_v4()
    ));
    mxr_compose::private_tmp::write_private(&path, content.as_bytes())?;

    let edit_result: anyhow::Result<Draft> = async {
        let editor = mxr_compose::editor::resolve_editor(None);
        mxr_compose::editor::spawn_editor(&editor, &path, None).await?;
        let edited = std::fs::read_to_string(&path)?;
        let (frontmatter, body) = mxr_compose::frontmatter::parse_compose_file(&edited)?;
        validate_compose_draft(&frontmatter, &body, false)?;
        let updated = mxr_compose::draft_codec::apply_edited_compose_file(
            &draft,
            &edited,
            chrono::Utc::now(),
        )?;
        expect_ack(
            client
                .request(Request::UpdateDraft {
                    draft: updated.clone(),
                })
                .await?,
        )?;
        Ok(updated)
    }
    .await;
    let updated = edit_result.map_err(|error| {
        anyhow::anyhow!("{error}\nYour unsent edits remain at {}", path.display())
    })?;

    let _ = std::fs::remove_file(&path);
    println!(
        "Draft updated: {} (linked provider draft synchronized if present)",
        updated.id
    );
    Ok(())
}

/// Resolve the sending address for an account by id. Used when editing a
/// stored draft, where we have `draft.account_id` but not the CLI's
/// `--from`/`--account` selector string that `resolve_compose_account` expects.
async fn resolve_account_email(
    client: &mut IpcClient,
    account_id: &AccountId,
) -> anyhow::Result<String> {
    let resp = client.request(Request::ListAccounts).await?;
    let accounts = crate::commands::expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::Accounts { accounts },
        } => Some(accounts),
        _ => None,
    })?;
    accounts
        .into_iter()
        .find(|account| &account.account_id == account_id)
        .map(|account| account.email)
        .ok_or_else(|| anyhow::anyhow!("Account {account_id} not found"))
}

pub async fn send_outcome(
    operation_id: String,
    account: String,
    format: Option<OutputFormat>,
    expected_workspace: Option<mxr_protocol::ArchiveWorkspaceData>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let owner = expected_workspace.ok_or_else(|| anyhow::anyhow!("Send outcome recovery requires --expected-workspace retained from the original review; do not infer it from the selected daemon"))?;
    client.expect_workspace(owner).await?;
    let account_id = resolve_optional_account(&mut client, Some(&account))
        .await?
        .ok_or_else(|| anyhow::anyhow!("An account is required"))?;
    let response = client
        .request(Request::GetSendOutcome {
            account_id,
            operation_id,
        })
        .await?;
    let data = crate::commands::expect_response(response, |response| match response {
        Response::Ok {
            data: ResponseData::SendOutcome { outcome },
        } => Some(outcome),
        _ => None,
    })?;
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&data)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(&data)?),
        _ => println!("{}", serde_json::to_string_pretty(&data)?),
    }
    Ok(())
}

pub async fn recover_send_outcome(
    operation_id: String,
    account: String,
    format: Option<OutputFormat>,
    expected_workspace: Option<mxr_protocol::ArchiveWorkspaceData>,
    dry_run: bool,
    expected_evidence_sha256: Option<String>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let owner = expected_workspace.ok_or_else(|| {
        anyhow::anyhow!(
            "Recovery requires the original --expected-workspace; never infer a new owner"
        )
    })?;
    client.expect_workspace(owner).await?;
    let account_id = resolve_optional_account(&mut client, Some(&account))
        .await?
        .ok_or_else(|| anyhow::anyhow!("Account is required"))?;
    let response = client
        .request(Request::RecoverSendOutcome {
            account_id,
            operation_id,
            dry_run,
            expected_evidence_sha256,
        })
        .await?;
    match response {
        Response::Ok { data } => {
            crate::output::print_json(&data, format.unwrap_or(OutputFormat::Json))
        }
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
    }
}

pub struct SavedSendReview {
    pub expected_workspace: Option<mxr_protocol::ArchiveWorkspaceData>,
    pub expected_revision: Option<i64>,
    pub operation_id: Option<String>,
}

pub async fn send_draft(
    draft_id: String,
    account: Option<String>,
    dry_run: bool,
    format: Option<OutputFormat>,
    override_safety_token: Option<String>,
    remind_after: Option<String>,
    review: SavedSendReview,
) -> anyhow::Result<()> {
    let draft_id = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    if let Some(owner) = &review.expected_workspace {
        client.expect_workspace(owner.clone()).await?;
    }
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    if dry_run {
        let draft = get_draft_for_account(&mut client, &draft_id, account_id.as_ref()).await?;
        if client.is_paired_remote() || draft.intent == mxr_core::DraftIntent::Forward {
            return print_remote_draft_preview(&mut client, &draft, true, format).await;
        }
        let effective_from =
            resolve_effective_from(&mut client, &draft.account_id, draft.from.as_ref()).await?;
        print_draft_preview(
            Some(&client.capture_workspace().await?),
            &draft,
            &effective_from,
            true,
            format,
        )?;
        return Ok(());
    }
    let reviewed_owner = review.expected_workspace.ok_or_else(|| anyhow::anyhow!("Review with mxr send {draft_id} --dry-run --format json, then supply --expected-workspace from that preview; retained work is never rebound automatically"))?;
    client.expect_workspace(reviewed_owner).await?;
    let reviewed_revision = review.expected_revision.ok_or_else(|| anyhow::anyhow!("Review with mxr send {draft_id} --dry-run, then supply --expected-revision from that preview"))?;
    let identity = mxr_core::SendIdentity {
        operation_id: review
            .operation_id
            .unwrap_or_else(|| format!("{draft_id}:{reviewed_revision}")),
        expected_revision: reviewed_revision,
    };
    let remind_at = parse_remind_after(remind_after.as_deref(), chrono::Utc::now())?;
    if let Some(account_id) = &account_id {
        if let Response::Ok {
            data: ResponseData::SendOutcome {
                outcome: Some(outcome),
            },
        } = client
            .request(Request::GetSendOutcome {
                account_id: account_id.clone(),
                operation_id: identity.operation_id.clone(),
            })
            .await?
        {
            if outcome.identity != identity || outcome.draft_id != draft_id {
                anyhow::bail!("Send identity conflicts with the retained reviewed command");
            }
            match outcome.state {
                mxr_core::SendOutcomeState::Waiting => {
                    print_waiting_outcome(&outcome, format)?;
                    return Ok(());
                }
                mxr_core::SendOutcomeState::Accepted => {
                    return crate::output::print_json(
                        &serde_json::json!({"operation_id": identity.operation_id, "draft_id": draft_id, "state": "accepted", "local_message_id": outcome.local_message_id}),
                        format.unwrap_or(OutputFormat::Json),
                    );
                }
                mxr_core::SendOutcomeState::Unknown => anyhow::bail!(
                    "Acceptance is uncertain; query the original operation and do not resend"
                ),
                mxr_core::SendOutcomeState::NotAccepted => (),
            }
        }
    }
    let draft = get_draft_for_account(&mut client, &draft_id, account_id.as_ref()).await?;
    if draft.revision != Some(reviewed_revision) {
        anyhow::bail!("Reviewed draft revision is stale; review again before sending");
    }
    print_send_recovery(
        &draft.account_id,
        &identity,
        &client.capture_workspace().await?,
    );
    let response = client
        .request(Request::SendStoredDraft {
            managed_attachments_reviewed: true,
            send_identity: Some(identity.clone()),
            draft_id: draft_id.clone(),
            override_safety_token,
        })
        .await?;
    if print_waiting_response(&response, format.clone())? {
        return Ok(());
    }
    let receipt = expect_send_receipt(response)?;
    set_auto_reminder_after_send(&mut client, receipt.as_ref(), remind_at).await?;
    report_promises_after_send(&mut client, receipt.as_ref(), format.clone()).await;
    let payload = serde_json::json!({"operation_id": identity.operation_id, "draft_id": draft_id, "state": "accepted", "local_message_id": receipt.as_ref().map(|r| &r.local_message_id)});
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&payload)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(&payload)?),
        _ => println!("Sent draft {draft_id}"),
    }
    Ok(())
}

/// Say what the sent message promised, read back from the stored Sent copy.
/// An older daemon that returns no receipt gets no note.
async fn report_promises_after_send(
    client: &mut IpcClient,
    receipt: Option<&SendReceiptInfo>,
    format: Option<OutputFormat>,
) {
    let Some(receipt) = receipt else {
        return;
    };
    crate::commands::promises::report_after_send(client, &receipt.local_message_id, format).await;
}

/// Build the safety-check context for a CLI `--check` invocation. Pulls
/// `thread_id` from the draft's reply headers so the answer-coverage
/// check (and any future thread-scoped check) has the parent thread to
/// load. `no_llm` short-circuits LLM-backed checks.
pub(crate) fn build_check_context(
    draft: &Draft,
    no_llm: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> DraftSafetyContextData {
    let thread_id = draft
        .reply_headers
        .as_ref()
        .and_then(|h| h.thread_id.as_deref())
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .map(mxr_core::ThreadId::from_uuid);
    DraftSafetyContextData {
        mode: DraftSafetyModeData::Check,
        reply_all: matches!(draft.intent, mxr_core::DraftIntent::ReplyAll),
        original_message_id: None,
        thread_id,
        allow_llm: !no_llm,
        proposed_send_at: Some(now),
    }
}

/// Run `mxr send <draft-id> --check`. Loads the draft from the daemon
/// and submits it through the safety pipeline without sending. Exits
/// non-zero when at least one Blocker issue is present.
pub async fn check_send(
    draft_id: String,
    account: Option<String>,
    format: Option<OutputFormat>,
    no_llm: bool,
) -> anyhow::Result<()> {
    let draft_id = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let draft = get_draft_for_account(&mut client, &draft_id, account_id.as_ref()).await?;

    resolve_effective_from(&mut client, &draft.account_id, draft.from.as_ref()).await?;

    let context = build_check_context(&draft, no_llm, chrono::Utc::now());
    let resp = client
        .request(Request::CheckDraftSafety {
            draft: draft.clone(),
            context,
        })
        .await?;
    let report = match resp {
        Response::Ok {
            data: ResponseData::DraftSafetyReportResponse { report },
        } => report,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response from CheckDraftSafety"),
    };

    let resolved = resolve_format(format);
    if matches!(resolved, OutputFormat::Json) {
        let json = serde_json::to_string_pretty(&report)?;
        println!("{json}");
    } else if matches!(resolved, OutputFormat::Jsonl) {
        let lines = jsonl(std::slice::from_ref(&report))?;
        print!("{lines}");
    } else {
        print_safety_report_table(&draft, &report);
    }

    if !report.allowed {
        std::process::exit(2);
    }
    Ok(())
}

/// Run `mxr compose ... --check`. Builds a transient draft from CLI
/// args (NOT persisted; no daemon-side draft row created) and runs the
/// safety pipeline against it. Exits non-zero when at least one
/// Blocker issue is present. Mirrors `check_send` but for the inline
/// compose path used by ad-hoc scripts and pipelines.
pub async fn compose_check(options: ComposeOptions, no_llm: bool) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let (account, from_override) = resolve_compose_sender(
        &mut client,
        options.from.as_deref(),
        options.account.as_deref(),
    )
    .await?;
    let from_seed = from_override.unwrap_or_else(|| account.email.clone());

    let html_input = super::compose_html::read_html_input(&super::compose_html::HtmlComposeArgs {
        html_file: options.html_file.clone(),
        html_stdin: options.html_stdin,
        text_file: options.text_file.clone(),
        inline: options.inline.clone(),
        signature_html: options.signature_html.clone(),
    })?;
    let body_text = if html_input.is_some() {
        String::new()
    } else {
        read_body_input(options.body, options.body_stdin)?.unwrap_or_default()
    };

    let frontmatter = mxr_compose::frontmatter::ComposeFrontmatter {
        to: options.to.clone().unwrap_or_default(),
        cc: options.cc.clone().unwrap_or_default(),
        bcc: options.bcc.clone().unwrap_or_default(),
        subject: options.subject.clone().unwrap_or_default(),
        from: from_seed,
        attach: attachment_strings(&options.attach),
        signature: None,
        ..Default::default()
    };
    let snippet_ctx = snippet_context_from_frontmatter(&frontmatter);
    let body =
        expand_compose_snippets_with_context(&mut client, body_text, Some(&snippet_ctx)).await?;
    let mut draft = draft_from_frontmatter(
        account.account_id,
        mxr_core::DraftIntent::New,
        &frontmatter,
        body,
    )?;
    if let Some(html) = html_input {
        apply_html_body(&mut draft, html);
    }

    resolve_effective_from(&mut client, &draft.account_id, draft.from.as_ref()).await?;

    let context = build_check_context(&draft, no_llm, chrono::Utc::now());
    let resp = client
        .request(Request::CheckDraftSafety {
            draft: draft.clone(),
            context,
        })
        .await?;
    let report = match resp {
        Response::Ok {
            data: ResponseData::DraftSafetyReportResponse { report },
        } => report,
        Response::Error { message, kind, .. } => return Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response from CheckDraftSafety"),
    };

    let resolved = resolve_format(options.format);
    if matches!(resolved, OutputFormat::Json) {
        let json = serde_json::to_string_pretty(&report)?;
        println!("{json}");
    } else if matches!(resolved, OutputFormat::Jsonl) {
        let lines = jsonl(std::slice::from_ref(&report))?;
        print!("{lines}");
    } else {
        print_safety_report_table(&draft, &report);
    }

    if !report.allowed {
        std::process::exit(2);
    }
    Ok(())
}

fn print_safety_report_table(draft: &Draft, report: &mxr_core::DraftSafetyReport) {
    let verdict = match report.verdict {
        mxr_core::DraftSafetyVerdict::Safe => "SAFE",
        mxr_core::DraftSafetyVerdict::Warn => "WARN",
        mxr_core::DraftSafetyVerdict::Blocked => "BLOCKED",
    };
    println!("Draft {} → {}", draft.id, verdict);
    if report.issues.is_empty() {
        println!("  no issues");
        return;
    }
    for issue in &report.issues {
        let sev = match issue.severity {
            mxr_core::DraftSafetySeverity::Info => "info",
            mxr_core::DraftSafetySeverity::Warning => "warn",
            mxr_core::DraftSafetySeverity::Blocker => "BLOCK",
        };
        println!("  [{sev}] {:?}: {}", issue.code, issue.message);
        if let Some(detail) = &issue.detail {
            println!("        {detail}");
        }
    }
}

pub async fn schedule_send(
    draft_id: String,
    account: Option<String>,
    when: String,
    expected_revision: Option<i64>,
    expected_workspace: Option<mxr_protocol::ArchiveWorkspaceData>,
) -> anyhow::Result<()> {
    let draft_id = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let send_at = crate::commands::time::parse_time_arg(&when, chrono::Utc::now())?;
    let mut client = IpcClient::connect().await?;
    let owner = expected_workspace.ok_or_else(|| {
        anyhow::anyhow!("Scheduling requires --expected-workspace from the original send preview")
    })?;
    client.expect_workspace(owner).await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let draft = get_draft_for_account(&mut client, &draft_id, account_id.as_ref()).await?;
    let revision = expected_revision.ok_or_else(|| {
        anyhow::anyhow!("Scheduling requires --expected-revision from mxr send --dry-run")
    })?;
    anyhow::ensure!(
        draft.revision == Some(revision),
        "Reviewed draft revision is stale"
    );
    let resp = client
        .request(Request::ScheduleSend {
            managed_attachments_reviewed: true,
            expected_revision: Some(revision),
            draft_id: draft_id.clone(),
            send_at,
            undo_window: false,
        })
        .await?;
    match resp {
        Response::Ok {
            data: ResponseData::Ack,
        } => {
            let pretty = send_at
                .with_timezone(&chrono::Local)
                .format("%a %b %e %H:%M");
            println!("Scheduled draft {draft_id} for {pretty}");
            Ok(())
        }
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
}

pub async fn cancel_scheduled_send(
    draft_id: String,
    account: Option<String>,
) -> anyhow::Result<()> {
    let draft_id = DraftId::from_uuid(uuid::Uuid::parse_str(&draft_id)?);
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    get_draft_for_account(&mut client, &draft_id, account_id.as_ref()).await?;
    let resp = client
        .request(Request::CancelScheduledSend {
            draft_id: draft_id.clone(),
            undo_window: false,
        })
        .await?;
    match resp {
        Response::Ok {
            data: ResponseData::Ack,
        } => {
            println!("Cancelled scheduled send for draft {draft_id}");
            Ok(())
        }
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
}

/// Resolve which account a compose sends from and its optional owned-address
/// From override, from `--from` plus an optional `--account` disambiguator.
///
/// `--from` may name an account (key/name/id/primary email) or an owned
/// address (primary or a registered alias). Only an *exact owned-address*
/// match becomes a From override (and also fixes the account); a bare account
/// selector — even one that merely contains `@` but isn't an owned address —
/// leaves the From at the account primary. An address registered on several
/// accounts is ambiguous and requires `--account`.
async fn resolve_compose_sender(
    client: &mut IpcClient,
    explicit_from: Option<&str>,
    explicit_account: Option<&str>,
) -> anyhow::Result<(AccountSummaryData, Option<String>)> {
    let resp = client.request(Request::ListAccounts).await?;
    let accounts = crate::commands::expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::Accounts { accounts },
        } => Some(accounts),
        _ => None,
    })?;
    let from = explicit_from
        .map(str::trim)
        .filter(|value| !value.is_empty());

    if let Some(account_sel) = explicit_account
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let account = select_compose_account(&accounts, Some(account_sel))?;
        let override_addr = match from.filter(|value| value.contains('@')) {
            Some(value) if account_owns_address(client, &account, value).await? => {
                Some(value.to_string())
            }
            Some(value) => anyhow::bail!(
                "`{value}` is not an owned address of account `{}`. \
                 Register it with `mxr accounts addresses add {} {value}`.",
                account.email,
                account.key.as_deref().unwrap_or(account.email.as_str()),
            ),
            None => None,
        };
        return Ok((account, override_addr));
    }

    if let Some(value) = from.filter(|value| value.contains('@')) {
        let owners = accounts_owning_address(client, &accounts, value).await?;
        match owners.as_slice() {
            [account] => return Ok((account.clone(), Some(value.to_string()))),
            [_, _, ..] => {
                let candidates = owners
                    .iter()
                    .map(|account| account.key.clone().unwrap_or_else(|| account.email.clone()))
                    .collect::<Vec<_>>()
                    .join(", ");
                anyhow::bail!(
                    "`{value}` is registered on multiple accounts ({candidates}); \
                     pass --account <account> to choose which to send from."
                );
            }
            [] => {}
        }
    }

    let account = select_compose_account(&accounts, from)?;
    Ok((account, None))
}

/// True when `email` is the account's primary or one of its registered aliases
/// (case-insensitive). Costs one `ListAccountAddresses` round-trip only when
/// the primary doesn't already match.
async fn account_owns_address(
    client: &mut IpcClient,
    account: &AccountSummaryData,
    email: &str,
) -> anyhow::Result<bool> {
    if account.email.eq_ignore_ascii_case(email) {
        return Ok(true);
    }
    let resp = client
        .request(Request::ListAccountAddresses {
            account_id: account.account_id.clone(),
        })
        .await?;
    let addresses = crate::commands::expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::AccountAddresses { addresses },
        } => Some(addresses),
        _ => None,
    })?;
    Ok(addresses
        .iter()
        .any(|address| address.email.eq_ignore_ascii_case(email)))
}

/// Every send-capable account that owns `email` (primary or alias). Used to
/// detect alias ambiguity across accounts.
async fn accounts_owning_address(
    client: &mut IpcClient,
    accounts: &[AccountSummaryData],
    email: &str,
) -> anyhow::Result<Vec<AccountSummaryData>> {
    let mut owners = Vec::new();
    for account in accounts
        .iter()
        .filter(|account| account.enabled && account.send_kind.is_some())
    {
        if account_owns_address(client, account, email).await? {
            owners.push(account.clone());
        }
    }
    Ok(owners)
}

/// The chosen From for a reply/forward: an explicit `--from` override when
/// present and non-empty, otherwise the daemon-computed `default` (the
/// delivered-to owned address).
fn from_override_or(explicit_from: Option<&str>, default: &str) -> String {
    explicit_from
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or_else(|| default.to_string(), str::to_string)
}

fn select_compose_account(
    accounts: &[AccountSummaryData],
    explicit_from: Option<&str>,
) -> anyhow::Result<AccountSummaryData> {
    let send_capable = accounts
        .iter()
        .filter(|account| account.enabled && account.send_kind.is_some())
        .collect::<Vec<_>>();

    if let Some(value) = explicit_from
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let value_lower = value.to_ascii_lowercase();
        let matches = send_capable
            .iter()
            .filter(|account| {
                account.email.eq_ignore_ascii_case(value)
                    || account.name.eq_ignore_ascii_case(value)
                    || account
                        .key
                        .as_deref()
                        .is_some_and(|key| key.eq_ignore_ascii_case(value))
                    || account
                        .account_id
                        .to_string()
                        .eq_ignore_ascii_case(&value_lower)
            })
            .copied()
            .collect::<Vec<_>>();
        return match matches.as_slice() {
            [account] => Ok((*account).clone()),
            [] => anyhow::bail!("No send-capable account matches `{value}`"),
            _ => anyhow::bail!("Multiple send-capable accounts match `{value}`"),
        };
    }

    send_capable
        .iter()
        .find(|account| account.is_default)
        .copied()
        .or_else(|| send_capable.first().copied())
        .map(|account| (*account).clone())
        .ok_or_else(|| anyhow::anyhow!("No send-capable account configured"))
}

fn read_body_input(body: Option<String>, body_stdin: bool) -> anyhow::Result<Option<String>> {
    if let Some(body) = body {
        return Ok(Some(body));
    }
    if body_stdin {
        use std::io::Read;
        let mut stdin_body = String::new();
        std::io::stdin().read_to_string(&mut stdin_body)?;
        return Ok(Some(stdin_body));
    }
    Ok(None)
}

async fn resolve_compose_signature(
    client: &mut IpcClient,
    account_id: &AccountId,
    from_email: &str,
    kind: SignatureContextData,
    name: Option<&str>,
    disabled: bool,
) -> anyhow::Result<Option<mxr_compose::ComposeSignature>> {
    if disabled {
        return Ok(None);
    }
    let name = name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    let response = client
        .request(Request::ResolveSignature {
            name,
            kind,
            account_id: Some(account_id.clone()),
            from_email: Some(from_email.to_string()),
        })
        .await?;
    match response {
        Response::Ok {
            data: ResponseData::ResolvedSignature { signature },
        } => Ok(signature.map(|signature| mxr_compose::ComposeSignature {
            name: signature.name,
            body: signature.body,
        })),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response"),
    }
}

fn apply_signature_to_body(
    body: String,
    signature: Option<&mxr_compose::ComposeSignature>,
) -> String {
    match signature {
        Some(signature) => mxr_compose::append_signature_to_body(&body, &signature.body),
        None => body,
    }
}

async fn expand_compose_snippets(client: &mut IpcClient, body: String) -> anyhow::Result<String> {
    expand_compose_snippets_with_context(client, body, None).await
}

async fn expand_compose_snippets_with_context(
    client: &mut IpcClient,
    body: String,
    context: Option<&SnippetContext>,
) -> anyhow::Result<String> {
    if !body.contains(';') && !body.contains('{') {
        return Ok(body);
    }

    let response = client.request(Request::ListSnippets).await?;
    let snippets = crate::commands::expect_response(response, |response| match response {
        Response::Ok {
            data: ResponseData::Snippets { snippets },
        } => Some(snippets),
        _ => None,
    })?;
    Ok(expand_snippet_keywords_with_context(
        &body, &snippets, context,
    ))
}

/// Contextual values surfaced to snippets at expansion time.
///
/// Built-in tokens like `{first_name}` and `{thread_subject}` resolve
/// against this context. Tokens with no value (or with `context = None`)
/// are left as-is so the unresolved-token warning at send-time can still
/// fire if the user forgot to fill them in manually.
#[derive(Debug, Default, Clone)]
pub(crate) struct SnippetContext {
    pub first_name: Option<String>,
    pub full_name: Option<String>,
    pub thread_subject: Option<String>,
}

impl SnippetContext {
    fn is_empty(&self) -> bool {
        self.first_name.is_none() && self.full_name.is_none() && self.thread_subject.is_none()
    }
}

/// Build a snippet expansion context from a compose frontmatter.
///
/// We use the FIRST address in `to:` for `{first_name}` / `{full_name}`
/// — the user's "primary" recipient. A reply with the original sender
/// in `to:` is the common shape, so this captures the intent without
/// guessing. CC/BCC are deliberately ignored: those are observers, not
/// the person you're addressing.
pub(crate) fn snippet_context_from_frontmatter(
    frontmatter: &mxr_compose::frontmatter::ComposeFrontmatter,
) -> SnippetContext {
    let recipients =
        mxr_compose::parse_strict_address_list("to", &frontmatter.to).unwrap_or_default();
    let primary = recipients.first();
    let full_name = primary
        .and_then(|addr| addr.name.clone())
        .map(|name| name.trim().trim_matches('"').to_string());
    let first_name = full_name
        .as_ref()
        .and_then(|name| first_name_from_full(name))
        .or_else(|| {
            primary.and_then(|addr| {
                addr.email
                    .split('@')
                    .next()
                    .filter(|local| !local.is_empty())
                    .map(std::string::ToString::to_string)
            })
        });
    let thread_subject = strip_reply_forward_prefix(&frontmatter.subject);
    SnippetContext {
        first_name,
        full_name,
        thread_subject,
    }
}

fn first_name_from_full(name: &str) -> Option<String> {
    if let Some((_last, after_comma)) = name.split_once(',') {
        let candidate = after_comma
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches('"');
        if !candidate.is_empty() {
            return Some(candidate.to_string());
        }
    }
    name.split_whitespace()
        .next()
        .map(|s| s.trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
}

fn strip_reply_forward_prefix(subject: &str) -> Option<String> {
    let trimmed = subject.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut current = trimmed;
    loop {
        let lower = current.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("re:")
            .or_else(|| lower.strip_prefix("fwd:"))
            .or_else(|| lower.strip_prefix("fw:"))
        {
            current = current[current.len() - rest.len()..].trim_start();
            continue;
        }
        break;
    }
    if current.is_empty() {
        None
    } else {
        Some(current.to_string())
    }
}

fn expect_saved_draft(response: Response) -> anyhow::Result<Draft> {
    crate::commands::expect_response(response, |response| match response {
        Response::Ok {
            data: ResponseData::Draft { draft },
        } if draft.revision.is_some() => Some(draft),
        _ => None,
    })
}

#[cfg(test)]
fn expand_snippet_keywords(body: &str, snippets: &[SnippetData]) -> String {
    expand_snippet_keywords_with_context(body, snippets, None)
}

fn expand_snippet_keywords_with_context(
    body: &str,
    snippets: &[SnippetData],
    context: Option<&SnippetContext>,
) -> String {
    if snippets.is_empty() {
        return expand_builtin_snippet_vars(body, context);
    }
    let by_name = snippets
        .iter()
        .map(|snippet| (snippet.name.as_str(), snippet.body.as_str()))
        .collect::<HashMap<_, _>>();

    let mut output = String::with_capacity(body.len());
    let mut index = 0;
    while index < body.len() {
        let rest = &body[index..];
        if !rest.starts_with(';') || !is_snippet_boundary(body, index) {
            let ch = rest.chars().next().expect("non-empty rest");
            output.push(ch);
            index += ch.len_utf8();
            continue;
        }

        let name_start = index + 1;
        let mut name_end = name_start;
        for (offset, ch) in body[name_start..].char_indices() {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                name_end = name_start + offset + ch.len_utf8();
            } else {
                break;
            }
        }

        if name_end == name_start {
            output.push(';');
            index += 1;
            continue;
        }

        let name = &body[name_start..name_end];
        if let Some(replacement) = by_name.get(name) {
            output.push_str(&expand_builtin_snippet_vars(replacement, context));
            index = name_end;
        } else {
            output.push_str(&body[index..name_end]);
            index = name_end;
        }
    }

    expand_builtin_snippet_vars(&output, context)
}

fn expand_builtin_snippet_vars(template: &str, context: Option<&SnippetContext>) -> String {
    let now = chrono::Local::now();
    let mut out = template
        .replace("{today}", &now.format("%Y-%m-%d").to_string())
        .replace("{date}", &now.format("%Y-%m-%d").to_string())
        .replace("{year}", &now.format("%Y").to_string());
    if let Some(ctx) = context.filter(|ctx| !ctx.is_empty()) {
        if let Some(name) = ctx.first_name.as_deref() {
            out = out.replace("{first_name}", name);
        }
        if let Some(name) = ctx.full_name.as_deref() {
            out = out.replace("{full_name}", name);
        }
        if let Some(subject) = ctx.thread_subject.as_deref() {
            out = out.replace("{thread_subject}", subject);
        }
    }
    out
}

fn is_snippet_boundary(body: &str, semicolon_index: usize) -> bool {
    if semicolon_index == 0 {
        return true;
    }
    body[..semicolon_index]
        .chars()
        .next_back()
        .is_some_and(|ch| ch.is_whitespace() || matches!(ch, '(' | '[' | '{' | '"' | '\''))
}

fn rewrite_compose_frontmatter(
    path: &std::path::Path,
    cc: Option<String>,
    bcc: Option<String>,
    attach: Vec<String>,
) -> anyhow::Result<()> {
    if cc.is_none() && bcc.is_none() && attach.is_empty() {
        return Ok(());
    }
    let content = std::fs::read_to_string(path)?;
    let (mut frontmatter, body) = mxr_compose::frontmatter::parse_compose_file(&content)?;
    if let Some(cc) = cc {
        frontmatter.cc = cc;
    }
    if let Some(bcc) = bcc {
        frontmatter.bcc = bcc;
    }
    if !attach.is_empty() {
        frontmatter.attach.extend(attach);
    }
    let updated = mxr_compose::frontmatter::render_compose_file(&frontmatter, &body, None)?;
    std::fs::write(path, updated)?;
    Ok(())
}

fn attachment_strings(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect()
}

fn file_attachment_count(draft: &Draft) -> usize {
    draft.attachments.len()
        + draft
            .managed_attachments
            .iter()
            .flatten()
            .filter(|part| part.content_id.is_none())
            .count()
}

fn draft_from_frontmatter(
    account_id: AccountId,
    fallback_intent: mxr_core::DraftIntent,
    frontmatter: &mxr_compose::frontmatter::ComposeFrontmatter,
    body: String,
) -> anyhow::Result<Draft> {
    if mxr_compose::contains_header_control_chars(&frontmatter.subject) {
        anyhow::bail!("Subject contains forbidden control characters");
    }
    if frontmatter
        .in_reply_to
        .as_deref()
        .is_some_and(mxr_compose::contains_header_control_chars)
    {
        anyhow::bail!("In-Reply-To contains forbidden control characters");
    }
    if frontmatter
        .references
        .iter()
        .any(|reference| mxr_compose::contains_header_control_chars(reference))
    {
        anyhow::bail!("References contains forbidden control characters");
    }
    let from = mxr_compose::draft_codec::parse_from_field(&frontmatter.from)?;
    let to = mxr_compose::parse_strict_address_list("to", &frontmatter.to)
        .map_err(anyhow::Error::msg)?;
    let cc = mxr_compose::parse_strict_address_list("cc", &frontmatter.cc)
        .map_err(anyhow::Error::msg)?;
    let bcc = mxr_compose::parse_strict_address_list("bcc", &frontmatter.bcc)
        .map_err(anyhow::Error::msg)?;
    let now = chrono::Utc::now();
    let reply_headers = frontmatter
        .in_reply_to
        .as_ref()
        .map(|in_reply_to| ReplyHeaders {
            in_reply_to: in_reply_to.clone(),
            references: frontmatter.references.clone(),
            thread_id: frontmatter.thread_id.clone(),
        });
    let mut draft = Draft {
        revision: Some(1),
        id: DraftId::new(),
        account_id,
        from,
        reply_headers,
        intent: if frontmatter.intent == mxr_core::DraftIntent::New {
            fallback_intent
        } else {
            frontmatter.intent
        },
        to,
        cc,
        bcc,
        subject: frontmatter.subject.clone(),
        content: DraftContent::markdown(body),
        inline_assets: Vec::new(),
        managed_attachments: None,
        attachments: frontmatter.attach.iter().map(PathBuf::from).collect(),
        inline_calendar_reply: None,
        created_at: now,
        updated_at: now,
    };
    mxr_compose::forward::apply(&mut draft, frontmatter)?;
    Ok(draft)
}

fn validate_compose_draft(
    frontmatter: &mxr_compose::frontmatter::ComposeFrontmatter,
    body: &str,
    sending: bool,
) -> anyhow::Result<()> {
    let issues = if sending {
        mxr_compose::validate_draft(frontmatter, body)
    } else {
        mxr_compose::validate_draft_for_save(frontmatter, body)
    };
    for issue in &issues {
        eprintln!("{issue}");
    }
    if issues.iter().any(mxr_compose::ComposeValidation::is_error) {
        anyhow::bail!("Draft validation failed");
    }
    mxr_compose::attachments::resolve_attachment_paths(
        &frontmatter
            .attach
            .iter()
            .filter(|path| !path.starts_with("mxr-resource:"))
            .map(PathBuf::from)
            .collect::<Vec<_>>(),
    )?;
    Ok(())
}

fn expect_ack(resp: Response) -> anyhow::Result<()> {
    crate::commands::expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::Ack | ResponseData::Draft { .. },
        } => Some(()),
        Response::Ok {
            data: ResponseData::SendReceipt { .. },
        } => Some(()),
        _ => None,
    })
}

/// Decode a daemon response from `Request::SendDraft` / `SendStoredDraft`.
/// Returns the message ids minted during synthetic Sent ingestion.
/// Falls back to `None` for older daemons that still return `Ack`.
fn expect_send_receipt(resp: Response) -> anyhow::Result<Option<SendReceiptInfo>> {
    crate::commands::expect_response(resp, |response| match response {
        Response::Ok {
            data:
                ResponseData::SendReceipt {
                    local_message_id,
                    provider_message_id,
                    rfc2822_message_id,
                },
        } => Some(Some(SendReceiptInfo {
            local_message_id,
            provider_message_id,
            rfc2822_message_id,
        })),
        Response::Ok {
            data: ResponseData::SendOutcome {
                outcome: Some(outcome),
            },
        } if outcome.state == mxr_core::SendOutcomeState::Accepted => Some(None),
        Response::Ok {
            data: ResponseData::Ack,
        } => Some(None),
        _ => None,
    })
}

fn print_waiting_outcome(
    outcome: &mxr_core::DraftSendOutcome,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let retry_at = outcome.recovery.as_ref().and_then(|status| status.retry_at);
    match resolve_format(format.clone()) {
        OutputFormat::Json | OutputFormat::Jsonl => crate::output::print_json(
            &serde_json::json!({
                "operation_id": outcome.identity.operation_id, "draft_id": outcome.draft_id,
                "state": "waiting", "retry_at": retry_at, "outcome": outcome,
            }),
            format.unwrap_or(OutputFormat::Json),
        ),
        _ => {
            println!(
                "Waiting for the mail provider; retrying automatically at {}. Operation: {}",
                retry_at.map_or_else(|| "the provider deadline".into(), |at| at.to_rfc3339()),
                outcome.identity.operation_id
            );
            Ok(())
        }
    }
}

fn print_waiting_response(
    response: &Response,
    format: Option<OutputFormat>,
) -> anyhow::Result<bool> {
    if let Response::Ok {
        data: ResponseData::SendOutcome {
            outcome: Some(outcome),
        },
    } = response
    {
        if outcome.state == mxr_core::SendOutcomeState::Waiting {
            print_waiting_outcome(outcome, format)?;
            return Ok(true);
        }
    }
    Ok(false)
}

struct SendReceiptInfo {
    local_message_id: mxr_core::MessageId,
    #[allow(dead_code)]
    provider_message_id: Option<String>,
    #[allow(dead_code)]
    rfc2822_message_id: String,
}

/// `--remind-after` resolved before anything is sent: the instant to store
/// and how to say it back, or an error that stops the send.
#[derive(Debug)]
struct RemindAt {
    at: chrono::DateTime<chrono::Utc>,
    description: String,
}

fn parse_remind_after(
    remind_after: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<Option<RemindAt>> {
    remind_after
        .map(|when| {
            crate::commands::time::resolve_time_arg(when, now).map(|resolution| RemindAt {
                at: resolution.at,
                description: resolution.description,
            })
        })
        .transpose()
}

fn auto_reminder_request_after_send(
    receipt: Option<&SendReceiptInfo>,
    remind_at: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<Request> {
    let Some(receipt) = receipt else {
        anyhow::bail!("daemon did not return a sent message id; cannot set reminder");
    };
    Ok(Request::SetAutoReminder {
        sent_message_id: receipt.local_message_id.clone(),
        remind_at,
    })
}

async fn set_auto_reminder_after_send(
    client: &mut IpcClient,
    receipt: Option<&SendReceiptInfo>,
    remind: Option<RemindAt>,
) -> anyhow::Result<()> {
    let Some(remind) = remind else {
        return Ok(());
    };
    let follow_up = async {
        match client
            .request(auto_reminder_request_after_send(receipt, remind.at)?)
            .await?
        {
            Response::Ok {
                data: ResponseData::Ack,
            } => Ok(()),
            Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
            _ => anyhow::bail!("Unexpected response setting reminder"),
        }
    }
    .await;
    match follow_up {
        Ok(()) => eprintln!("Reminder set for {}", remind.description),
        Err(error) => eprintln!("Send accepted; reminder setup failed: {error}. Do not resend."),
    }
    Ok(())
}

/// Resolve (and ownership-validate) the effective From a draft would send
/// from, via the daemon — the same choke point the real send uses, so a
/// preview shows exactly the From a send would use and fails identically on
/// an unowned override.
async fn resolve_effective_from(
    client: &mut IpcClient,
    account_id: &AccountId,
    from: Option<&Address>,
) -> anyhow::Result<Address> {
    let resp = client
        .request(Request::ResolveSendFrom {
            account_id: account_id.clone(),
            from: from.cloned(),
        })
        .await?;
    match resp {
        Response::Ok {
            data: ResponseData::ResolvedSendFrom { from },
        } => Ok(from),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected response from ResolveSendFrom"),
    }
}

async fn print_remote_draft_preview(
    client: &mut IpcClient,
    draft: &Draft,
    sending: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let context = build_check_context(draft, true, chrono::Utc::now());
    let response = client
        .request(Request::PreviewDraft {
            draft: draft.clone(),
            context,
            pending_attachments: Vec::new(),
        })
        .await?;
    match response {
        Response::Ok {
            data:
                ResponseData::DraftPreview {
                    requires_save,
                    draft,
                    from,
                    workspace,
                    send_identity,
                    pending_attachments,
                    report,
                },
        } => crate::output::print_json(
            &serde_json::json!({"action": if sending { "send" } else { "save draft" }, "dry_run": true, "expected_workspace": workspace, "draft": draft, "from": from, "send_identity": send_identity, "pending_attachments": pending_attachments, "safety_report": report,"requires_save":requires_save}),
            format.unwrap_or(OutputFormat::Json),
        ),
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("Unexpected portable preview response"),
    }
}

#[derive(serde::Serialize)]
struct DraftPreviewOutput<'a> {
    expected_workspace: Option<&'a mxr_protocol::ArchiveWorkspaceData>,
    action: &'static str,
    dry_run: bool,
    send_identity: mxr_core::SendIdentity,
    /// Effective From the send would use (primary or the validated override).
    from: &'a Address,
    draft: &'a Draft,
}

fn print_draft_preview(
    workspace: Option<&mxr_protocol::ArchiveWorkspaceData>,
    draft: &Draft,
    effective_from: &Address,
    sending: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let action = if sending { "send" } else { "save draft" };
    match resolve_format(format) {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&DraftPreviewOutput {
                expected_workspace: workspace,
                action,
                dry_run: true,
                send_identity: mxr_core::SendIdentity::for_draft(draft),
                from: effective_from,
                draft,
            })?
        ),
        OutputFormat::Jsonl => println!(
            "{}",
            serde_json::to_string(&DraftPreviewOutput {
                expected_workspace: workspace,
                action,
                dry_run: true,
                send_identity: mxr_core::SendIdentity::for_draft(draft),
                from: effective_from,
                draft,
            })?
        ),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "action",
                "dry_run",
                "draft_id",
                "account_id",
                "from",
                "to",
                "cc",
                "bcc",
                "subject",
                "body_bytes",
                "attachments",
            ])?;
            writer.write_record(vec![
                action.to_string(),
                "true".to_string(),
                draft.id.as_str(),
                draft.account_id.as_str(),
                format_addresses(std::slice::from_ref(effective_from)),
                format_addresses(&draft.to),
                format_addresses(&draft.cc),
                format_addresses(&draft.bcc),
                draft.subject.clone(),
                draft.content.byte_len().to_string(),
                file_attachment_count(draft).to_string(),
            ])?;
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => println!("{}", draft.id),
        OutputFormat::Table => {
            println!("Would {action}:");
            println!("  id: {}", draft.id);
            let identity = mxr_core::SendIdentity::for_draft(draft);
            println!("  revision: {}", identity.expected_revision);
            println!("  operation: {}", identity.operation_id);
            if sending && draft.revision.is_some() {
                println!(
                    "  send: mxr send {} --expected-revision {} --expected-workspace '{}'",
                    draft.id,
                    identity.expected_revision,
                    serde_json::to_string(&workspace)?
                );
            }
            println!(
                "  from: {}",
                format_addresses(std::slice::from_ref(effective_from))
            );
            println!("  to: {}", format_addresses(&draft.to));
            println!("  cc: {}", format_addresses(&draft.cc));
            println!("  bcc: {}", format_addresses(&draft.bcc));
            println!("  subject: {}", draft.subject);
            println!("  attachments: {}", file_attachment_count(draft));
        }
    }
    Ok(())
}

fn format_addresses(addresses: &[Address]) -> String {
    addresses
        .iter()
        .map(|address| match address.name.as_deref() {
            Some(name) if !name.is_empty() => format!("{name} <{}>", address.email),
            _ => address.email.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_send_recovery(
    account: &mxr_core::AccountId,
    identity: &mxr_core::SendIdentity,
    owner: &mxr_protocol::ArchiveWorkspaceData,
) {
    eprintln!(
        "Send operation: {} (recover with mxr send-outcome '{}' --account {} --expected-workspace '{}'). If the response is lost, query this operation; do not rerun compose, reply or forward.",
        identity.operation_id, identity.operation_id, account, serde_json::to_string(owner).unwrap_or_default()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::mutations::helpers::requires_confirmation;
    use mxr_protocol::{AccountEditModeData, AccountSourceData, AccountSummaryData};

    #[tokio::test]
    async fn forward_non_editor_paths_keep_the_seeded_original_and_prepend_intro() {
        for intro in [None, Some("Please review".to_string())] {
            let original = "From: alice@example.com\nDate: Sun, 25 Oct 2026\nSubject: Reports\nTo: me@example.com\n\nOriginal reports.";
            let (fm, body, path) = build_compose_draft(
                mxr_compose::ComposeKind::Forward {
                    subject: "Reports".into(),
                    original_context: original.into(),
                    source: None,
                },
                "me@example.com",
                intro.clone(),
                true,
                None,
                vec![],
            )
            .await
            .unwrap();
            assert!(path.is_none());
            assert_eq!(fm.intent, mxr_core::DraftIntent::Forward);
            assert!(body.contains(original), "{body:?}");
            if let Some(intro) = intro {
                assert!(body.starts_with(&intro), "{body:?}");
            }
        }
    }

    fn account(
        key: &str,
        email: &str,
        is_default: bool,
        send_kind: Option<&str>,
    ) -> AccountSummaryData {
        AccountSummaryData {
            identity: None,
            account_id: mxr_core::AccountId::from_provider_id("test", email),
            key: Some(key.into()),
            name: key.into(),
            email: email.into(),
            provider_kind: send_kind.unwrap_or("imap").into(),
            sync_kind: Some("imap".into()),
            send_kind: send_kind.map(str::to_string),
            enabled: true,
            is_default,
            source: AccountSourceData::Config,
            editable: AccountEditModeData::Full,
            sync: None,
            send: None,
            capabilities: Default::default(),
        }
    }

    #[test]
    fn compose_account_selection_uses_default_send_account() {
        let accounts = vec![
            account("personal", "me@example.com", false, Some("smtp")),
            account("work", "work@example.com", true, Some("gmail")),
        ];

        let selected = select_compose_account(&accounts, None).unwrap();

        assert_eq!(selected.email, "work@example.com");
    }

    #[test]
    fn draft_from_frontmatter_parses_recipients_and_reply_headers() {
        let frontmatter = mxr_compose::frontmatter::ComposeFrontmatter {
            to: "\"Last, First\" <first@example.com>, second@example.com".into(),
            cc: String::new(),
            bcc: "hidden@example.com".into(),
            subject: "Hello".into(),
            from: "me@example.com".into(),
            in_reply_to: Some("<reply@example.com>".into()),
            intent: mxr_core::DraftIntent::ReplyAll,
            references: vec!["<root@example.com>".into()],
            thread_id: None,
            attach: Vec::new(),
            signature: None,
            forward_source: None,
        };

        let draft = draft_from_frontmatter(
            mxr_core::AccountId::new(),
            mxr_core::DraftIntent::Reply,
            &frontmatter,
            "body".into(),
        )
        .unwrap();

        assert_eq!(draft.to.len(), 2);
        assert_eq!(draft.to[0].name.as_deref(), Some("Last, First"));
        assert_eq!(draft.bcc[0].email, "hidden@example.com");
        assert_eq!(draft.intent, mxr_core::DraftIntent::ReplyAll);
        assert_eq!(
            draft.reply_headers.unwrap().in_reply_to,
            "<reply@example.com>"
        );
    }

    #[test]
    fn draft_from_frontmatter_rejects_header_injection_and_group_smuggling() {
        for bad_to in [
            "alice@example.org\r\nBcc: attacker@evil.example",
            "alice@example.org\nBcc: attacker@evil.example",
            "alice@example.org\0",
            "alice@example.org Bcc: attacker@evil.example",
        ] {
            let fm = frontmatter_with(bad_to, "Hello");
            assert!(
                draft_from_frontmatter(
                    mxr_core::AccountId::new(),
                    mxr_core::DraftIntent::New,
                    &fm,
                    "body".into(),
                )
                .is_err(),
                "to={bad_to:?} must be rejected"
            );
        }

        for bad_subject in [
            "Hello\r\nBcc: attacker@evil.example",
            "Hello\nBcc: attacker@evil.example",
            "Hello\0",
        ] {
            let fm = frontmatter_with("alice@example.org", bad_subject);
            assert!(
                draft_from_frontmatter(
                    mxr_core::AccountId::new(),
                    mxr_core::DraftIntent::New,
                    &fm,
                    "body".into(),
                )
                .is_err(),
                "subject={bad_subject:?} must be rejected"
            );
        }
    }

    fn snippet(name: &str, body: &str) -> SnippetData {
        let now = chrono::Utc::now();
        SnippetData {
            name: name.into(),
            body: body.into(),
            vars: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn snippet_keywords_expand_at_word_boundaries() {
        let body = "Hi ;thanks\n\n;sig".to_string();
        let snippets = vec![
            snippet("thanks", "thanks for reaching out"),
            snippet("sig", "Best,\nmxr"),
        ];

        let expanded = expand_snippet_keywords(&body, &snippets);

        assert_eq!(expanded, "Hi thanks for reaching out\n\nBest,\nmxr");
    }

    fn frontmatter_with(to: &str, subject: &str) -> mxr_compose::frontmatter::ComposeFrontmatter {
        mxr_compose::frontmatter::ComposeFrontmatter {
            to: to.into(),
            cc: String::new(),
            bcc: String::new(),
            subject: subject.into(),
            from: "me@example.com".into(),
            attach: Vec::new(),
            signature: None,
            ..Default::default()
        }
    }

    /// Phase 3.1: `{first_name}` resolves to the recipient's display
    /// name's first token. The user is replying to "Alice Smith" — the
    /// salutation should read "Hi Alice", not "Hi Alice Smith" or worse,
    /// the literal token.
    #[test]
    fn first_name_resolves_from_recipient_display_name() {
        let fm = frontmatter_with("Alice Smith <alice@example.com>", "Q3 plans");
        let ctx = snippet_context_from_frontmatter(&fm);

        let body = "Hi {first_name},\n\nLet's chat.";
        let expanded = expand_snippet_keywords_with_context(body, &[], Some(&ctx));

        assert_eq!(expanded, "Hi Alice,\n\nLet's chat.");
    }

    #[test]
    fn confirmation_required_for_destructive_or_batch_actions() {
        assert!(requires_confirmation(true, false, 1, false));
        assert!(requires_confirmation(false, true, 1, false));
        assert!(requires_confirmation(false, false, 2, false));
        assert!(!requires_confirmation(false, false, 1, false));
        assert!(!requires_confirmation(true, true, 5, true));
    }

    mod check_context_tests {
        use super::super::build_check_context;
        use chrono::Utc;
        use mxr_core::types::Draft;
        use mxr_core::{AccountId, DraftId, DraftIntent, ReplyHeaders};

        fn draft_with(reply_headers: Option<ReplyHeaders>, intent: DraftIntent) -> Draft {
            Draft {
                revision: Some(1),
                id: DraftId::new(),
                account_id: AccountId::new(),
                from: None,
                reply_headers,
                intent,
                to: vec![],
                cc: vec![],
                bcc: vec![],
                subject: "subj".into(),
                content: mxr_core::types::DraftContent::markdown("body"),
                inline_assets: Vec::new(),
                managed_attachments: None,
                attachments: vec![],
                inline_calendar_reply: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            }
        }

        /// Default behavior: LLM-backed checks are enabled. Users opt
        /// out with --no-llm (e.g., to skip rate-limited cloud models
        /// or save tokens).
        #[test]
        fn build_check_context_no_llm_flag_disables_llm() {
            let draft = draft_with(None, DraftIntent::New);
            let with_llm = build_check_context(&draft, false, Utc::now());
            let without_llm = build_check_context(&draft, true, Utc::now());
            assert!(with_llm.allow_llm, "default should allow LLM");
            assert!(!without_llm.allow_llm, "--no-llm must disable LLM");
        }
    }

    mod remind_after_tests {
        use super::super::{auto_reminder_request_after_send, parse_remind_after, SendReceiptInfo};
        use chrono::{TimeZone, Utc};
        use mxr_core::MessageId;
        use mxr_protocol::Request;

        #[test]
        fn remind_after_builds_set_auto_reminder_request_from_send_receipt() {
            let message_id = MessageId::new();
            let receipt = SendReceiptInfo {
                local_message_id: message_id.clone(),
                provider_message_id: Some("provider-1".into()),
                rfc2822_message_id: "<sent@example.com>".into(),
            };
            let now = Utc.with_ymd_and_hms(2026, 5, 14, 12, 0, 0).unwrap();

            let remind = parse_remind_after(Some("in 1h"), now).unwrap().unwrap();
            let request = auto_reminder_request_after_send(Some(&receipt), remind.at).unwrap();

            match request {
                Request::SetAutoReminder {
                    sent_message_id,
                    remind_at,
                } => {
                    assert_eq!(sent_message_id, message_id);
                    assert_eq!(remind_at, now + chrono::Duration::hours(1));
                }
                other => panic!("Expected SetAutoReminder request, got {other:?}"),
            }
        }

        #[test]
        fn an_unreadable_remind_after_is_an_error_before_any_send() {
            let now = Utc.with_ymd_and_hms(2026, 5, 14, 12, 0, 0).unwrap();

            let error = parse_remind_after(Some("frday"), now).unwrap_err();

            assert!(error.to_string().contains("frday"), "{error}");
        }
    }

    /// Assembling an HTML body onto a draft, and the structured outcome the
    /// compose command reports.
    mod html_compose_tests {
        use super::super::{apply_html_body, compose_result_output};
        use crate::cli::OutputFormat;
        use crate::commands::mutations::compose_html::HtmlComposeInput;
        use mxr_core::types::{Address, Draft, DraftContent, InlineAsset};
        use mxr_core::{AccountId, DraftId, DraftIntent};
        use std::path::PathBuf;

        const HTML: &str = "<html><body><table><tr><td style=\"color:#333\">\
Quarterly numbers are in the table below.</td></tr></table></body></html>";

        fn draft() -> Draft {
            Draft {
                revision: Some(1),
                id: DraftId::new(),
                account_id: AccountId::new(),
                from: None,
                reply_headers: None,
                intent: DraftIntent::New,
                to: vec![Address {
                    name: None,
                    email: "alice@example.com".into(),
                }],
                cc: vec![],
                bcc: vec![],
                subject: "Quarterly numbers".into(),
                content: DraftContent::markdown(""),
                inline_assets: Vec::new(),
                managed_attachments: None,
                attachments: vec![],
                inline_calendar_reply: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            }
        }

        fn frontmatter() -> mxr_compose::frontmatter::ComposeFrontmatter {
            mxr_compose::frontmatter::ComposeFrontmatter {
                to: "alice@example.com".into(),
                subject: "Quarterly numbers".into(),
                from: "me@example.com".into(),
                ..Default::default()
            }
        }

        fn empty_body_warning(body: &str) -> bool {
            mxr_compose::validate_draft(&frontmatter(), body)
                .iter()
                .any(|issue| issue.to_string().contains("Message body is empty"))
        }

        #[test]
        fn applying_an_html_body_generates_the_text_alternative_validation_reads() {
            let mut draft = draft();
            apply_html_body(
                &mut draft,
                HtmlComposeInput {
                    html: HTML.to_string(),
                    text: None,
                    inline_assets: Vec::new(),
                },
            );

            let text = draft.content.analysis_text();
            assert!(
                text.contains("Quarterly numbers"),
                "generated alternative lost the body copy: {text:?}"
            );
            assert!(
                !empty_body_warning(text),
                "a valid HTML body must not validate as an empty message"
            );
        }

        fn html_draft_for_output() -> Draft {
            let mut draft = draft();
            draft.attachments = vec![PathBuf::from("/tmp/notes.txt")];
            apply_html_body(
                &mut draft,
                HtmlComposeInput {
                    html: HTML.to_string(),
                    text: None,
                    inline_assets: vec![InlineAsset {
                        cid: "logo".into(),
                        path: PathBuf::from("/tmp/logo.png"),
                    }],
                },
            );
            draft
        }

        /// The documented JSON contract. `mxr-mailmerge` reads `draft_id` out
        /// of this payload, so dropping or renaming a field breaks a shipped
        /// consumer.
        #[test]
        fn json_output_carries_the_documented_fields() {
            let draft = html_draft_for_output();
            let out = compose_result_output("save_draft", &draft, None, Some(OutputFormat::Json))
                .unwrap();

            let payload: serde_json::Value = serde_json::from_str(&out).unwrap();
            assert_eq!(payload["action"], "save_draft");
            assert_eq!(payload["draft_id"], draft.id.as_str().as_str());
            assert_eq!(payload["account_id"], draft.account_id.as_str().as_str());
            assert_eq!(payload["subject"], "Quarterly numbers");
            assert_eq!(payload["to"], serde_json::json!(["alice@example.com"]));
            assert_eq!(payload["content_kind"], "html");
            assert_eq!(payload["inline_count"], 1);
            assert_eq!(payload["attachment_count"], 1);
        }
    }

    mod non_interactive_draft_edit_tests {
        use super::super::{apply_non_interactive_draft_patch, compose_result_output, DraftPatch};
        use crate::cli::OutputFormat;
        use chrono::{TimeZone, Utc};
        use mxr_core::id::{AccountId, DraftAttachmentId, DraftId};
        use mxr_core::types::{
            Address, Draft, DraftAttachment, DraftContent, DraftIntent, InlineAsset, ReplyHeaders,
        };
        use std::path::PathBuf;

        fn rich_markdown_draft() -> Draft {
            let created_at = Utc.with_ymd_and_hms(2026, 6, 1, 10, 0, 0).unwrap();
            let draft_id = DraftId::new();
            let account_id = AccountId::new();
            Draft {
                revision: Some(4),
                id: draft_id.clone(),
                account_id: account_id.clone(),
                from: Some(Address {
                    name: Some("Sender".into()),
                    email: "sender@example.com".into(),
                }),
                reply_headers: Some(ReplyHeaders {
                    in_reply_to: "<orig@example.com>".into(),
                    references: vec!["<root@example.com>".into(), "<orig@example.com>".into()],
                    thread_id: Some("thread-1".into()),
                }),
                intent: DraftIntent::ReplyAll,
                to: vec![Address {
                    name: Some("Alice".into()),
                    email: "alice@example.com".into(),
                }],
                cc: vec![Address {
                    name: None,
                    email: "bob@example.com".into(),
                }],
                bcc: vec![Address {
                    name: None,
                    email: "audit@example.com".into(),
                }],
                subject: "Original subject".into(),
                content: DraftContent::markdown("Original body"),
                inline_assets: Vec::new(),
                managed_attachments: Some(vec![DraftAttachment {
                    id: DraftAttachmentId::new(),
                    draft_id,
                    account_id,
                    filename: "kept.pdf".into(),
                    mime_type: "application/pdf".into(),
                    content_id: None,
                    length_bytes: 128,
                    content_location: None,
                    sha256: "abc123".into(),
                }]),
                attachments: vec![PathBuf::from("/tmp/existing.txt")],
                inline_calendar_reply: None,
                created_at,
                updated_at: created_at,
            }
        }

        #[test]
        fn patch_updates_only_supplied_fields_and_preserves_metadata() {
            let existing = rich_markdown_draft();
            let updated_at = Utc.with_ymd_and_hms(2026, 6, 2, 12, 30, 0).unwrap();

            let patched = apply_non_interactive_draft_patch(
                &existing,
                DraftPatch {
                    subject: Some("Updated subject".into()),
                    body: Some("Updated body".into()),
                    attach: vec![PathBuf::from("/tmp/added.pdf")],
                    ..Default::default()
                },
                updated_at,
            )
            .unwrap();

            assert_eq!(patched.id, existing.id);
            assert_eq!(patched.account_id, existing.account_id);
            assert_eq!(patched.revision, existing.revision);
            assert_eq!(patched.reply_headers, existing.reply_headers);
            assert_eq!(patched.intent, existing.intent);
            assert_eq!(patched.from, existing.from);
            assert_eq!(patched.to, existing.to);
            assert_eq!(patched.cc, existing.cc);
            assert_eq!(patched.bcc, existing.bcc);
            assert_eq!(patched.created_at, existing.created_at);
            assert_eq!(patched.updated_at, updated_at);
            assert_eq!(patched.subject, "Updated subject");
            assert_eq!(patched.content.markdown_source(), Some("Updated body"));
            assert_eq!(patched.managed_attachments, existing.managed_attachments);
            assert_eq!(
                patched.attachments,
                vec![
                    PathBuf::from("/tmp/existing.txt"),
                    PathBuf::from("/tmp/added.pdf")
                ]
            );
        }

        #[test]
        fn patch_clears_recipients_and_from_when_empty_and_allows_empty_save_fields() {
            let existing = rich_markdown_draft();
            let updated_at = Utc.with_ymd_and_hms(2026, 6, 2, 12, 30, 0).unwrap();

            let patched = apply_non_interactive_draft_patch(
                &existing,
                DraftPatch {
                    to: Some(String::new()),
                    cc: Some(String::new()),
                    bcc: Some(String::new()),
                    from: Some(String::new()),
                    subject: Some(String::new()),
                    ..Default::default()
                },
                updated_at,
            )
            .unwrap();

            assert!(patched.to.is_empty());
            assert!(patched.cc.is_empty());
            assert!(patched.bcc.is_empty());
            assert!(patched.from.is_none());
            assert!(patched.subject.is_empty());
            assert_eq!(patched.content.markdown_source(), Some("Original body"));
        }

        #[test]
        fn patch_rejects_html_body_overwrite_but_allows_metadata_only_edits() {
            let mut existing = rich_markdown_draft();
            existing.content = DraftContent::html("<p>Hello</p>", Some("Hello".into()));
            existing.inline_assets = vec![InlineAsset {
                cid: "logo".into(),
                path: PathBuf::from("/tmp/logo.png"),
            }];
            let updated_at = Utc.with_ymd_and_hms(2026, 6, 2, 12, 30, 0).unwrap();

            let err = apply_non_interactive_draft_patch(
                &existing,
                DraftPatch {
                    body: Some("Markdown replacement".into()),
                    ..Default::default()
                },
                updated_at,
            )
            .unwrap_err();
            assert!(err.to_string().contains("HTML"), "{err}");

            let patched = apply_non_interactive_draft_patch(
                &existing,
                DraftPatch {
                    subject: Some("New HTML subject".into()),
                    ..Default::default()
                },
                updated_at,
            )
            .unwrap();
            assert_eq!(patched.subject, "New HTML subject");
            assert!(patched.content.is_html());
            assert_eq!(patched.inline_assets, existing.inline_assets);
        }

        #[test]
        fn patch_rejects_header_injection_and_invalid_addresses() {
            let existing = rich_markdown_draft();
            let updated_at = Utc.with_ymd_and_hms(2026, 6, 2, 12, 30, 0).unwrap();

            for bad_subject in [
                "Hi\r\nBcc: evil@example.com",
                "Hi\nBcc: evil@example.com",
                "Hi\0",
            ] {
                assert!(
                    apply_non_interactive_draft_patch(
                        &existing,
                        DraftPatch {
                            subject: Some(bad_subject.into()),
                            ..Default::default()
                        },
                        updated_at,
                    )
                    .is_err(),
                    "subject={bad_subject:?} must be rejected"
                );
            }

            for bad_addr in [
                "alice@example.com\r\nBcc: evil@example.com",
                "not-an-email",
                "alice@example.com\0",
            ] {
                assert!(
                    apply_non_interactive_draft_patch(
                        &existing,
                        DraftPatch {
                            to: Some(bad_addr.into()),
                            ..Default::default()
                        },
                        updated_at,
                    )
                    .is_err(),
                    "to={bad_addr:?} must be rejected"
                );
                assert!(
                    apply_non_interactive_draft_patch(
                        &existing,
                        DraftPatch {
                            cc: Some(bad_addr.into()),
                            ..Default::default()
                        },
                        updated_at,
                    )
                    .is_err(),
                    "cc={bad_addr:?} must be rejected"
                );
                assert!(
                    apply_non_interactive_draft_patch(
                        &existing,
                        DraftPatch {
                            from: Some(bad_addr.into()),
                            ..Default::default()
                        },
                        updated_at,
                    )
                    .is_err(),
                    "from={bad_addr:?} must be rejected"
                );
            }
        }

        #[test]
        fn update_draft_output_matches_compose_json_and_table_contracts() {
            let draft = rich_markdown_draft();

            let json =
                compose_result_output("update_draft", &draft, None, Some(OutputFormat::Json))
                    .unwrap();
            let payload: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(payload["action"], "update_draft");
            assert_eq!(payload["draft_id"], draft.id.as_str().as_str());
            assert_eq!(payload["revision"], 4);
            assert_eq!(payload["subject"], "Original subject");
            assert_eq!(payload["to"], serde_json::json!(["alice@example.com"]));

            let table =
                compose_result_output("update_draft", &draft, None, Some(OutputFormat::Table))
                    .unwrap();
            assert_eq!(table, format!("Draft updated: {}\n", draft.id));
        }
    }
}

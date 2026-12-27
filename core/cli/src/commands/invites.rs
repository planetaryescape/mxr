use crate::cli::OutputFormat;
use crate::commands::daemon_response_error;
use crate::commands::selection::parse_message_id;
use crate::commands::{ensure_message_account, expect_response, resolve_optional_account};
use crate::ipc_client::IpcClient;
use crate::output::{jsonl, resolve_format, terminal_block, terminal_text};
use mxr_protocol::{
    CalDavConnectionData, CalDavEventData, CalDavStatusData, CalDavWriteData, CalendarEventData,
    CalendarInviteActionData, CalendarInviteData, CalendarInviteResponsePreview, Request, Response,
    ResponseData,
};
use std::io::IsTerminal;

pub async fn show(
    message_id: String,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let message_id = parse_message_id(&message_id)?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    ensure_message_account(&mut client, &message_id, account_id.as_ref()).await?;
    let resp = client.request(Request::GetInvite { message_id }).await?;
    let invite = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::Invite { invite },
        } => Some(invite),
        _ => None,
    })?;

    print_invites(&[invite], resolve_format(format))
}

pub async fn list(
    limit: u32,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let resp = client
        .request(Request::ListInvites {
            account_id: account_id.clone(),
            limit,
        })
        .await?;
    let invites = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::Invites { invites },
        } => Some(invites),
        _ => None,
    })?;
    let invites: Vec<_> = invites
        .into_iter()
        .filter(|invite| {
            account_id
                .as_ref()
                .is_none_or(|id| invite.account_id == *id)
        })
        .collect();

    print_invites(&invites, resolve_format(format))
}

pub async fn backfill(account: Option<String>, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let resp = client
        .request(Request::BackfillCalendarInvites { account_id })
        .await?;
    let (backfilled, rehydrated) = expect_response(resp, |response| match response {
        Response::Ok {
            data:
                ResponseData::CalendarInviteBackfill {
                    backfilled,
                    rehydrated,
                },
        } => Some((backfilled, rehydrated)),
        _ => None,
    })?;

    let payload = serde_json::json!({ "backfilled": backfilled, "rehydrated": rehydrated });
    match resolve_format(format) {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&payload)?),
        OutputFormat::Jsonl => {
            println!("{}", serde_json::to_string(&payload)?);
        }
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["backfilled", "rehydrated"])?;
            writer.write_record([backfilled.to_string(), rehydrated.to_string()])?;
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => println!("{backfilled}"),
        OutputFormat::Table => println!(
            "Re-hydrated {rehydrated} attachment-only invite(s); rebuilt {backfilled} calendar-invite row(s)"
        ),
    }
    Ok(())
}

pub async fn reply(
    message_id: String,
    account: Option<String>,
    action: CalendarInviteActionData,
    dry_run: bool,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let message_id = parse_message_id(&message_id)?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    ensure_message_account(&mut client, &message_id, account_id.as_ref()).await?;
    let resp = client
        .request(Request::RespondInvite {
            message_id,
            action,
            dry_run,
        })
        .await?;

    match resp {
        Response::Ok {
            data: ResponseData::InviteResponsePreview { preview },
        } => print_preview(&preview, resolve_format(format)),
        Response::Ok {
            data: ResponseData::InviteResponseSent { result },
        } => match resolve_format(format) {
            OutputFormat::Json => {
                println!("{}", serde_json::to_string_pretty(&result)?);
                Ok(())
            }
            OutputFormat::Jsonl => {
                println!("{}", serde_json::to_string(&result)?);
                Ok(())
            }
            OutputFormat::Csv => {
                let mut writer = csv::Writer::from_writer(Vec::new());
                writer.write_record([
                    "message_id",
                    "action",
                    "provider_message_id",
                    "rfc2822_message_id",
                ])?;
                writer.write_record([
                    result.message_id.as_str(),
                    format!("{:?}", result.action),
                    result.provider_message_id.unwrap_or_default(),
                    result.rfc2822_message_id,
                ])?;
                println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
                Ok(())
            }
            OutputFormat::Ids => {
                println!("{}", result.rfc2822_message_id);
                Ok(())
            }
            OutputFormat::Table => {
                println!(
                    "{} calendar reply sent ({})",
                    result.action.label(),
                    result.rfc2822_message_id
                );
                Ok(())
            }
        },
        Response::Error { message, kind, .. } => Err(daemon_response_error(message, kind)),
        _ => anyhow::bail!("unexpected response from daemon"),
    }
}

fn print_preview(
    preview: &CalendarInviteResponsePreview,
    format: OutputFormat,
) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(preview)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(preview)?),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "message_id",
                "action",
                "attendee_email",
                "organizer_email",
                "subject",
            ])?;
            writer.write_record([
                preview.message_id.as_str(),
                format!("{:?}", preview.action),
                preview.attendee_email.clone(),
                preview.organizer_email.clone(),
                preview.subject.clone(),
            ])?;
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => println!("{}", preview.message_id),
        OutputFormat::Table => {
            println!("Dry run: {}", preview.action.label());
            println!("Message: {}", preview.message_id);
            println!("Attendee: {}", preview.attendee_email);
            println!("Organizer: {}", preview.organizer_email);
            println!("Subject: {}", preview.subject);
            if !preview.warnings.is_empty() {
                println!("Warnings:");
                for warning in &preview.warnings {
                    println!("  - {warning}");
                }
            }
            println!();
            println!("{}", preview.ics);
        }
    }
    Ok(())
}

fn print_invites(invites: &[CalendarInviteData], format: OutputFormat) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => {
            if invites.len() == 1 {
                println!("{}", serde_json::to_string_pretty(&invites[0])?);
            } else {
                println!("{}", serde_json::to_string_pretty(invites)?);
            }
        }
        OutputFormat::Jsonl => {
            println!("{}", jsonl(invites)?);
        }
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "message_id",
                "method",
                "uid",
                "sequence",
                "summary",
                "starts_at",
                "organizer",
                "rsvp_requested",
            ])?;
            for invite in invites {
                writer.write_record([
                    invite.message_id.as_str(),
                    invite.metadata.method.clone().unwrap_or_default(),
                    invite.metadata.uid.clone().unwrap_or_default(),
                    invite
                        .metadata
                        .sequence
                        .map(|sequence| sequence.to_string())
                        .unwrap_or_default(),
                    invite.metadata.summary.clone().unwrap_or_default(),
                    invite.metadata.starts_at.clone().unwrap_or_default(),
                    invite
                        .metadata
                        .organizer
                        .as_ref()
                        .map(|organizer| organizer.email.clone())
                        .unwrap_or_default(),
                    invite.metadata.rsvp_requested.to_string(),
                ])?;
            }
            println!("{}", String::from_utf8(writer.into_inner()?)?.trim_end());
        }
        OutputFormat::Ids => {
            for invite in invites {
                println!("{}", invite.message_id);
            }
        }
        OutputFormat::Table => {
            if invites.is_empty() {
                println!("No calendar invites");
            }
            for invite in invites {
                print_invite_table(invite);
            }
        }
    }
    Ok(())
}

fn print_invite_table(invite: &CalendarInviteData) {
    println!(
        "{}",
        invite
            .metadata
            .summary
            .as_deref()
            .unwrap_or("(untitled calendar invite)")
    );
    println!("Message: {}", invite.message_id);
    if let Some(method) = invite.metadata.method.as_deref() {
        println!("Method: {method}");
    }
    if let Some(uid) = invite.metadata.uid.as_deref() {
        println!("UID: {uid}");
    }
    if let Some(sequence) = invite.metadata.sequence {
        println!("Sequence: {sequence}");
    }
    if let Some(starts_at) = invite.metadata.starts_at.as_deref() {
        println!("Starts: {starts_at}");
    }
    if let Some(ends_at) = invite.metadata.ends_at.as_deref() {
        println!("Ends: {ends_at}");
    }
    if let Some(location) = invite.metadata.location.as_deref() {
        println!("Location: {location}");
    }
    if let Some(rrule) = invite.metadata.rrule.as_deref() {
        println!("Repeats: {rrule}");
    }
    if let Some(organizer) = invite.metadata.organizer.as_ref() {
        if let Some(name) = organizer.name.as_deref() {
            println!("Organizer: {name} <{}>", organizer.email);
        } else {
            println!("Organizer: {}", organizer.email);
        }
    }
    if !invite.metadata.attendees.is_empty() {
        println!("Attendees:");
        for attendee in &invite.metadata.attendees {
            let status = attendee.partstat.as_deref().unwrap_or("UNKNOWN");
            if let Some(name) = attendee.name.as_deref() {
                println!("  - {name} <{}> ({status})", attendee.email);
            } else {
                println!("  - {} ({status})", attendee.email);
            }
        }
    }
    if !invite.metadata.warnings.is_empty() {
        println!("Warnings:");
        for warning in &invite.metadata.warnings {
            println!("  - {warning}");
        }
    }
}

pub async fn list_events(
    limit: u32,
    since_utc: Option<i64>,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let resp = client
        .request(Request::ListCalendarEvents {
            account_id: account_id.clone(),
            limit,
            since_utc,
        })
        .await?;
    let events = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::CalendarEvents { events },
        } => Some(events),
        _ => None,
    })?;
    print_events(&events, resolve_format(format))
}

pub async fn export_ics(
    message_id: String,
    out: Option<std::path::PathBuf>,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let message_id = parse_message_id(&message_id)?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    ensure_message_account(&mut client, &message_id, account_id.as_ref()).await?;
    let resp = client
        .request(Request::ExportCalendarIcs { message_id })
        .await?;
    let (ics, filename) = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::CalendarIcs { ics, filename },
        } => Some((ics, filename)),
        _ => None,
    })?;
    if let Some(path) = out {
        std::fs::write(&path, &ics)?;
        match resolve_format(format) {
            OutputFormat::Json | OutputFormat::Jsonl => {
                println!(
                    "{}",
                    serde_json::json!({ "path": path, "filename": filename, "bytes": ics.len() })
                );
            }
            OutputFormat::Csv => {
                let mut writer = csv::Writer::from_writer(Vec::new());
                writer.write_record([
                    path.to_string_lossy().as_ref(),
                    filename.as_str(),
                    &ics.len().to_string(),
                ])?;
                print!("{}", String::from_utf8(writer.into_inner()?)?);
            }
            OutputFormat::Ids => println!("{}", path.display()),
            OutputFormat::Table => println!("Wrote {} ({} bytes)", path.display(), ics.len()),
        }
        return Ok(());
    }
    match resolve_format(format) {
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "filename": filename,
                    "ics": ics,
                }))?
            );
        }
        OutputFormat::Jsonl => {
            println!(
                "{}",
                serde_json::json!({ "filename": filename, "ics": ics })
            );
        }
        OutputFormat::Csv | OutputFormat::Ids | OutputFormat::Table => {
            if std::io::stdout().is_terminal() {
                println!("{}", terminal_block(&ics));
            } else {
                print!("{ics}");
            }
        }
    }
    Ok(())
}

fn print_events(events: &[CalendarEventData], format: OutputFormat) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(events)?),
        OutputFormat::Jsonl => {
            let out = jsonl(events)?;
            if !out.is_empty() {
                println!("{out}");
            }
        }
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "message_id",
                "event_kind",
                "stage",
                "title",
                "starts_at_utc",
                "starts_at_text",
                "location_or_url",
                "organizer",
                "confirmation_ref",
            ])?;
            for ev in events {
                writer.write_record([
                    ev.message_id.to_string(),
                    ev.event_kind.clone(),
                    ev.stage.clone(),
                    ev.title.clone(),
                    ev.starts_at_utc.map_or_else(String::new, |v| v.to_string()),
                    ev.starts_at_text.clone().unwrap_or_default(),
                    ev.location_or_url.clone().unwrap_or_default(),
                    ev.organizer.clone().unwrap_or_default(),
                    ev.confirmation_ref.clone().unwrap_or_default(),
                ])?;
            }
            print!("{}", String::from_utf8(writer.into_inner()?)?);
        }
        OutputFormat::Ids => {
            for ev in events {
                println!("{}", ev.message_id);
            }
        }
        OutputFormat::Table => {
            if events.is_empty() {
                println!("No calendar events");
                return Ok(());
            }
            for ev in events {
                println!(
                    "{} [{} / {}]",
                    terminal_text(&ev.title),
                    terminal_text(&ev.event_kind),
                    terminal_text(&ev.stage)
                );
                println!("Message: {}", ev.message_id);
                if let Some(starts) = ev.starts_at_text.as_deref() {
                    println!("When: {}", terminal_text(starts));
                } else if let Some(ts) = ev.starts_at_utc {
                    if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
                        println!("When: {}", dt.to_rfc3339());
                    }
                }
                if let Some(loc) = ev.location_or_url.as_deref() {
                    println!("Where: {}", terminal_text(loc));
                }
                if let Some(org) = ev.organizer.as_deref() {
                    println!("Organizer: {}", terminal_text(org));
                }
                if let Some(ref_code) = ev.confirmation_ref.as_deref() {
                    println!("Reference: {}", terminal_text(ref_code));
                }
                if let Some(href) = ev.caldav_href.as_deref() {
                    println!("CalDAV: {}", terminal_text(href));
                }
            }
        }
    }
    Ok(())
}

fn read_caldav_password() -> anyhow::Result<String> {
    let password = if std::io::stdin().is_terminal() {
        inquire::Password::new("CalDAV password or app password:")
            .without_confirmation()
            .prompt()?
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        line
    };
    let password = password.trim().to_string();
    if password.is_empty() {
        anyhow::bail!("no CalDAV password provided");
    }
    Ok(password)
}

pub async fn caldav_status(format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let resp = client.request(Request::GetCalDavStatus).await?;
    let status = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::CalDavStatus { status },
        } => Some(status),
        _ => None,
    })?;
    print_caldav_status(&status, resolve_format(format))
}

pub async fn caldav_events(
    start_utc: Option<i64>,
    end_utc: Option<i64>,
    limit: u32,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let resp = client
        .request(Request::ListCalDavEvents {
            start_utc,
            end_utc,
            limit,
        })
        .await?;
    let (events, connected, host) = expect_response(resp, |response| match response {
        Response::Ok {
            data:
                ResponseData::CalDavEvents {
                    events,
                    connected,
                    host,
                },
        } => Some((events, connected, host)),
        _ => None,
    })?;
    print_caldav_events(&events, connected, host.as_deref(), resolve_format(format))
}

pub async fn caldav_connect(
    url: String,
    username: String,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let password = read_caldav_password()?;
    let mut client = IpcClient::connect().await?;
    let resp = client
        .request(Request::SetCalDavConnection {
            connection: Some(CalDavConnectionData {
                url,
                username,
                password,
            }),
        })
        .await?;
    let status = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::CalDavStatus { status },
        } => Some(status),
        _ => None,
    })?;
    print_caldav_status(&status, resolve_format(format))
}

pub async fn caldav_disconnect(format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let resp = client
        .request(Request::SetCalDavConnection { connection: None })
        .await?;
    let status = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::CalDavStatus { status },
        } => Some(status),
        _ => None,
    })?;
    print_caldav_status(&status, resolve_format(format))
}

pub async fn caldav_push(
    message_id: String,
    dry_run: bool,
    force: bool,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let message_id = parse_message_id(&message_id)?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    ensure_message_account(&mut client, &message_id, account_id.as_ref()).await?;
    let resp = client
        .request(Request::PushCalendarEventCalDav {
            message_id,
            dry_run,
            force,
        })
        .await?;
    let result = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::CalDavWrite { result },
        } => Some(result),
        _ => None,
    })?;
    print_caldav_write(&result, resolve_format(format))
}

pub async fn caldav_delete(
    message_id: String,
    dry_run: bool,
    force: bool,
    account: Option<String>,
    format: Option<OutputFormat>,
) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let message_id = parse_message_id(&message_id)?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    ensure_message_account(&mut client, &message_id, account_id.as_ref()).await?;
    let resp = client
        .request(Request::DeleteCalendarEventCalDav {
            message_id,
            dry_run,
            force,
        })
        .await?;
    let result = expect_response(resp, |response| match response {
        Response::Ok {
            data: ResponseData::CalDavWrite { result },
        } => Some(result),
        _ => None,
    })?;
    print_caldav_write(&result, resolve_format(format))
}

fn print_caldav_status(status: &CalDavStatusData, format: OutputFormat) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(status)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(status)?),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["connected", "url", "username", "synced_events"])?;
            writer.write_record([
                status.connected.to_string(),
                status.url.clone().unwrap_or_default(),
                status.username.clone().unwrap_or_default(),
                status.synced_events.to_string(),
            ])?;
            print!("{}", String::from_utf8(writer.into_inner()?)?);
        }
        OutputFormat::Ids => println!("{}", status.url.as_deref().unwrap_or("")),
        OutputFormat::Table => {
            if status.connected {
                println!(
                    "CalDAV connected: {} ({}) · {} synced event(s)",
                    terminal_text(status.url.as_deref().unwrap_or("")),
                    terminal_text(status.username.as_deref().unwrap_or("")),
                    status.synced_events
                );
            } else {
                println!(
                    "CalDAV is not connected. Run `mxr invites caldav connect --url <URL> --username <USER>` to opt in."
                );
            }
        }
    }
    Ok(())
}

fn print_caldav_events(
    events: &[CalDavEventData],
    connected: bool,
    host: Option<&str>,
    format: OutputFormat,
) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "connected": connected,
                    "host": host,
                    "events": events,
                }))?
            );
        }
        OutputFormat::Jsonl => {
            for ev in events {
                println!("{}", serde_json::to_string(ev)?);
            }
        }
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "uid",
                "title",
                "starts_at_utc",
                "ends_at_utc",
                "all_day",
                "location",
                "href",
            ])?;
            for ev in events {
                writer.write_record([
                    ev.uid.as_str(),
                    ev.title.as_str(),
                    &ev.starts_at_utc.map(|t| t.to_string()).unwrap_or_default(),
                    &ev.ends_at_utc.map(|t| t.to_string()).unwrap_or_default(),
                    &ev.all_day.to_string(),
                    ev.location.as_deref().unwrap_or(""),
                    ev.href.as_str(),
                ])?;
            }
            print!("{}", String::from_utf8(writer.into_inner()?)?);
        }
        OutputFormat::Ids => {
            for ev in events {
                println!("{}", ev.uid);
            }
        }
        OutputFormat::Table => {
            if !connected {
                println!(
                    "CalDAV is not connected. Run `mxr invites caldav connect --url <URL> --username <USER>` to opt in."
                );
                return Ok(());
            }
            if events.is_empty() {
                println!(
                    "No CalDAV events in window ({})",
                    host.unwrap_or("connected")
                );
                return Ok(());
            }
            for ev in events {
                let when = ev
                    .starts_at_utc
                    .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                    .map(|dt| {
                        if ev.all_day {
                            dt.format("%Y-%m-%d (all day)").to_string()
                        } else {
                            dt.format("%Y-%m-%d %H:%M UTC").to_string()
                        }
                    })
                    .or_else(|| ev.starts_at_text.clone())
                    .unwrap_or_else(|| "undated".to_string());
                let loc = ev
                    .location
                    .as_deref()
                    .map(|l| format!(" · {}", terminal_text(l)))
                    .unwrap_or_default();
                println!(
                    "{}  {}{}",
                    terminal_text(&when),
                    terminal_text(&ev.title),
                    loc
                );
            }
        }
    }
    Ok(())
}

fn print_caldav_write(result: &CalDavWriteData, format: OutputFormat) -> anyhow::Result<()> {
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(result)?),
        OutputFormat::Jsonl => println!("{}", serde_json::to_string(result)?),
        OutputFormat::Csv => {
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record([
                "message_id",
                "action",
                "dry_run",
                "uid",
                "target_url",
                "etag",
            ])?;
            writer.write_record([
                result.message_id.to_string(),
                result.action.clone(),
                result.dry_run.to_string(),
                result.uid.clone(),
                result.target_url.clone(),
                result.etag.clone().unwrap_or_default(),
            ])?;
            print!("{}", String::from_utf8(writer.into_inner()?)?);
        }
        OutputFormat::Ids => println!("{}", result.href.as_deref().unwrap_or(&result.target_url)),
        OutputFormat::Table => {
            let prefix = if result.dry_run { "Dry run" } else { "CalDAV" };
            println!(
                "{prefix} ({}): {} [{} / {}]",
                terminal_text(&result.action),
                terminal_text(&result.title),
                terminal_text(&result.source_kind),
                terminal_text(&result.stage)
            );
            println!("Target: {}", terminal_text(&result.target_url));
            println!("UID: {}", terminal_text(&result.uid));
            if let Some(etag) = result.etag.as_deref() {
                println!("ETag: {}", terminal_text(etag));
            }
            if !result.warnings.is_empty() {
                println!("Warnings:");
                for warning in &result.warnings {
                    println!("  - {}", terminal_text(warning));
                }
            }
        }
    }
    Ok(())
}

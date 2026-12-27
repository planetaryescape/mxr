//! `mxr now`: the front page. People, Due soon, the Notices card and the
//! evening newsletter pick, as the daemon capped them, so the CLI shows the
//! same Now as the web app and the TUI.

use crate::cli::OutputFormat;
use crate::commands::account_mark::AccountMarks;
use crate::commands::{expect_response, resolve_optional_account};
use crate::ipc_client::IpcClient;
use crate::output::{resolve_format, terminal_text};
use mxr_protocol::{NowData, Request, Response, ResponseData};
use std::fmt::Write as _;

pub async fn run(account: Option<String>, format: Option<OutputFormat>) -> anyhow::Result<()> {
    let mut client = IpcClient::connect().await?;
    let account_id = resolve_optional_account(&mut client, account.as_deref()).await?;
    let now = expect_response(
        client.request(Request::GetNow { account_id }).await?,
        |response| match response {
            Response::Ok {
                data: ResponseData::Now { now },
            } => Some(now),
            _ => None,
        },
    )?;
    let format = resolve_format(format);
    let marks = if matches!(format, OutputFormat::Table) {
        AccountMarks::load(&mut client, account.is_some()).await?
    } else {
        AccountMarks::hidden()
    };
    print!("{}", render(&now, format, &marks)?);
    Ok(())
}

fn render(now: &NowData, format: OutputFormat, marks: &AccountMarks) -> anyhow::Result<String> {
    Ok(match format {
        OutputFormat::Json => format!("{}\n", serde_json::to_string_pretty(now)?),
        OutputFormat::Jsonl => items_jsonl(now)?,
        OutputFormat::Ids => {
            let mut out = String::new();
            for item in &now.breakthroughs {
                let _ = writeln!(out, "{}", item.thread_id);
            }
            for row in &now.people.rows {
                let _ = writeln!(out, "{}", row.row.thread_id);
            }
            for todo in &now.due_soon.todos {
                if let Some(thread_id) = &todo.todo.thread_id {
                    let _ = writeln!(out, "{thread_id}");
                }
            }
            if let Some(pick) = &now.reading {
                let _ = writeln!(out, "{}", pick.thread_id);
            }
            out
        }
        OutputFormat::Csv => csv(now),
        OutputFormat::Table => table(now, marks),
    })
}

/// One line per item on Now, each tagged with its section, in order.
fn items_jsonl(now: &NowData) -> anyhow::Result<String> {
    let mut out = String::new();
    for item in &now.breakthroughs {
        let mut value = serde_json::to_value(item)?;
        tag(&mut value, "breakthrough");
        let _ = writeln!(out, "{}", serde_json::to_string(&value)?);
    }
    for row in &now.people.rows {
        let mut value = serde_json::to_value(row)?;
        tag(&mut value, "people");
        let _ = writeln!(out, "{}", serde_json::to_string(&value)?);
    }
    for todo in &now.due_soon.todos {
        let mut value = serde_json::to_value(todo)?;
        tag(&mut value, "due_soon");
        let _ = writeln!(out, "{}", serde_json::to_string(&value)?);
    }
    if let Some(card) = &now.updates {
        let mut value = serde_json::to_value(card)?;
        tag(&mut value, "updates");
        let _ = writeln!(out, "{}", serde_json::to_string(&value)?);
    }
    if let Some(pick) = &now.reading {
        let mut value = serde_json::to_value(pick)?;
        tag(&mut value, "reading");
        let _ = writeln!(out, "{}", serde_json::to_string(&value)?);
    }
    Ok(out)
}

fn tag(value: &mut serde_json::Value, section: &str) {
    if let Some(object) = value.as_object_mut() {
        object.insert("section".into(), section.into());
    }
}

fn csv(now: &NowData) -> String {
    use super::owed::csv_escape;
    let mut out = String::from("section,id,title,why\n");
    for item in &now.breakthroughs {
        let who = item.sender_name.as_deref().unwrap_or(&item.sender_email);
        let _ = writeln!(
            out,
            "breakthrough,{},{},{}",
            item.thread_id,
            csv_escape(who),
            csv_escape(&item.why)
        );
    }
    for row in &now.people.rows {
        let who = row
            .row
            .counterparty_name
            .as_deref()
            .unwrap_or(&row.row.counterparty_email);
        let _ = writeln!(
            out,
            "people,{},{},{}",
            row.row.thread_id,
            csv_escape(who),
            csv_escape(&row.why)
        );
    }
    for todo in &now.due_soon.todos {
        let _ = writeln!(
            out,
            "due_soon,{},{},{}",
            todo.todo.id,
            csv_escape(&todo.todo.title),
            csv_escape(&todo.why)
        );
    }
    if let Some(card) = &now.updates {
        let _ = writeln!(out, "updates,,{},", csv_escape(&card.line));
    }
    if let Some(pick) = &now.reading {
        let _ = writeln!(
            out,
            "reading,{},{},{}",
            pick.thread_id,
            csv_escape(&pick.subject),
            csv_escape(&pick.why)
        );
    }
    out
}

fn section_title(out: &mut String, title: &str, more: Option<&str>) {
    let _ = match more {
        Some(more) => writeln!(out, "\n{title}  ({more})"),
        None => writeln!(out, "\n{title}"),
    };
}

fn format_unaccounted(now: &NowData) -> Option<String> {
    let u = now.unaccounted.as_ref()?;
    if u.unread_count == 0 {
        return None;
    }
    let noun = if u.unread_count == 1 {
        "email"
    } else {
        "emails"
    };
    if u.sample_senders.is_empty() {
        Some(format!(
            "Everything else in Inbox: {} unread {noun}.",
            u.unread_count
        ))
    } else {
        Some(format!(
            "Everything else in Inbox: {} unread {noun} ({}).",
            u.unread_count,
            u.sample_senders.join(", ")
        ))
    }
}

fn table(now: &NowData, marks: &AccountMarks) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}", terminal_text(&now.headline));
    if !now.breakthroughs.is_empty() {
        let more_flagged = (usize::try_from(now.breakthrough_total).unwrap_or(0)
            > now.breakthroughs.len())
        .then(|| format!("{} flagged", now.breakthrough_total));
        section_title(&mut out, "NEEDS ATTENTION", more_flagged.as_deref());
        for item in &now.breakthroughs {
            let who = item.sender_name.as_deref().unwrap_or(&item.sender_email);
            let acct = if marks.shown() {
                format!("{:<4} ", marks.cell(&item.account_id))
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "  {acct}{:<22}  {}",
                terminal_text(&super::owed::truncate(who, 22)),
                terminal_text(&item.subject)
            );
            let _ = writeln!(out, "    {}", terminal_text(&item.why));
        }
    }
    if let Some(empty) = &now.empty_state {
        if now.breakthroughs.is_empty() {
            let _ = writeln!(out, "\n{}", terminal_text(empty));
            if let Some(line) = format_unaccounted(now) {
                let _ = writeln!(out, "\n{}", terminal_text(&line));
            }
            return out;
        }
    }
    if !now.people.rows.is_empty() {
        section_title(&mut out, "PEOPLE", now.people.more_line.as_deref());
        if let Some(overload) = &now.people.overload_line {
            let _ = writeln!(out, "  {overload}");
        }
        for person in &now.people.rows {
            let row = &person.row;
            let who = row
                .counterparty_name
                .as_deref()
                .unwrap_or(&row.counterparty_email);
            let acct = if marks.shown() {
                format!("{:<4} ", marks.cell(&row.account_id))
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "  {acct}{:<22}  {}",
                terminal_text(&super::owed::truncate(who, 22)),
                terminal_text(&row.subject)
            );
            let _ = writeln!(out, "    {}", terminal_text(&person.why));
            if let Some(question) = &person.new_sender {
                let _ = writeln!(
                    out,
                    "    {} Answer with `mxr sender kind {} KIND`.",
                    question.question,
                    terminal_text(&question.sender_email)
                );
            }
        }
    }
    if !now.due_soon.todos.is_empty() {
        section_title(&mut out, "DUE SOON", now.due_soon.more_line.as_deref());
        for item in &now.due_soon.todos {
            let todo = &item.todo;
            let amount = todo
                .amount
                .as_ref()
                .map(|amount| format!("  {}", amount.display))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "  {}{}{}  {}",
                marks.prefix(&todo.account_id),
                terminal_text(&todo.title),
                amount,
                terminal_text(&todo.when_label)
            );
        }
    }
    if let Some(card) = &now.updates {
        let title = format!("NOTICES  {} digest", card.cut_label);
        section_title(&mut out, &title, card.more_line.as_deref());
        let _ = writeln!(out, "  {}", terminal_text(&card.headline));
        for line in &card.lines {
            let todo = line
                .in_todo
                .as_deref()
                .map(|label| format!("  ({label})"))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "  {}{:<20}  {}{todo}",
                marks.prefix(&line.account_id),
                terminal_text(&super::owed::truncate(&line.source_name, 20)),
                terminal_text(&line.fact)
            );
        }
    }
    if let Some(pick) = &now.reading {
        section_title(&mut out, "NEWSLETTERS", Some("for tonight"));
        let from = pick.sender_name.as_deref().unwrap_or(&pick.sender_email);
        let _ = writeln!(
            out,
            "  {}{}  {}",
            marks.prefix(&pick.account_id),
            terminal_text(from),
            terminal_text(&pick.subject)
        );
        let _ = writeln!(out, "    {}", terminal_text(&pick.why));
    }
    if let Some(not_now) = &now.not_now {
        let _ = writeln!(out, "\n{not_now}");
    }
    if let Some(line) = format_unaccounted(now) {
        let _ = writeln!(out, "\n{}", terminal_text(&line));
    }
    out
}

use chrono::{DateTime, Utc};
use mxr_sdk::types::TodoData;

use crate::ui::received_label::{received_label, DisplayZone};
use crate::ui::sanitize::one_line;
use crate::ui::updates_peek::preview_lines;

const FIELD_LABELS: [(&str, &str); 13] = [
    ("title", "What"),
    ("kind", "Kind"),
    ("counterparty", "Who"),
    ("amount", "Amount"),
    ("due_at", "Due"),
    ("act_by_at", "Act by"),
    ("payment_details", "Payment details"),
    ("payment_method", "Method"),
    ("attachment", "Attachment"),
    ("surface_at", "Shows up"),
    ("relevant_until", "Lets go"),
    ("action_url", "Link"),
    ("event_start", "Event"),
];

fn field_rank(field: &str) -> usize {
    FIELD_LABELS
        .iter()
        .position(|(name, _)| *name == field)
        .unwrap_or(FIELD_LABELS.len())
}

fn field_label(field: &str) -> String {
    FIELD_LABELS
        .iter()
        .find(|(name, _)| *name == field)
        .map_or_else(
            || field.replace('_', " "),
            |(_, label)| (*label).to_string(),
        )
}

pub(crate) fn peek_lines(
    todo: &TodoData,
    body: Option<&str>,
    now: DateTime<Utc>,
    zone: DisplayZone,
) -> Vec<String> {
    let mut lines = Vec::new();
    let when = one_line(&todo.when_label);
    if !when.is_empty() {
        lines.push(when);
    }
    if let Some(arrived) = todo.source_date {
        lines.push(format!("Arrived {}", received_label(arrived, now, zone)));
    }
    if let Some(filed) = todo.source_filed_at {
        lines.push(format!(
            "Left your inbox {}; this to-do is still open",
            zone.at(filed).format("%-d %b")
        ));
    }
    lines.push(one_line(&todo.why));
    if let Some(next) = &todo.next {
        lines.push(format!("Next: {}", one_line(next)));
    }
    if let Some(domain) = todo
        .action
        .as_ref()
        .and_then(|action| action.domain.as_deref())
    {
        lines.push(format!(
            "The link in the email goes to {}",
            one_line(domain)
        ));
    }
    lines.extend(body.map(preview_lines).unwrap_or_default());
    let mut seen = vec![todo.why.clone()];
    let mut fields: Vec<_> = todo
        .fields
        .iter()
        .filter(|field| !field.field.starts_with("asks_"))
        .collect();
    fields.sort_by_key(|field| field_rank(&field.field));
    for field in fields {
        let mut line = format!(
            "{}: {}",
            field_label(&field.field),
            one_line(&field.source_label)
        );
        if let Some(evidence) = field.evidence.as_ref().filter(|e| !seen.contains(e)) {
            line.push_str(&format!(": \u{201c}{}\u{201d}", one_line(evidence)));
            seen.push(evidence.clone());
        }
        if !field.checked {
            line.push_str(" (unchecked)");
        }
        lines.push(line);
    }
    if todo.source_message_id.is_some() {
        lines.push("o opens the email".to_string());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_controls_never_reach_the_peek() {
        let mut todo = crate::ui::todo_lens::tests::todo("t1", "Pay");
        todo.next = Some("Pay \u{1b}]0;pwned\u{7} soon".into());
        let lines = peek_lines(&todo, None, Utc::now(), DisplayZone::Local);
        assert!(lines.iter().all(|line| !line.contains('\u{1b}')));
    }
}

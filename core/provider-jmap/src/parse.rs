//! Parsing of RFC 8621 JMAP `Mailbox` and `Email` JSON objects into `mxr-core` types.

use chrono::{DateTime, Utc};
use mxr_core::{
    AccountId, Address, ArrivalEvidence, AttachmentDisposition, AttachmentId, AttachmentMeta,
    BodyPartSource, Envelope, Label, LabelId, LabelKind, MessageBody, MessageFlags, MessageId,
    MessageMetadata, MxrError, Role, SyncedMessage, ThreadId, UnsubscribeMethod,
};
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};

/// Parse one JMAP `Mailbox` JSON object into a [`Label`].
pub fn parse_mailbox(account_id: &AccountId, value: &Value) -> Result<Label, MxrError> {
    let provider_id = value
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| MxrError::Provider("JMAP Mailbox missing id".to_string()))?;
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or(provider_id)
        .to_string();
    let role = value
        .get("role")
        .and_then(Value::as_str)
        .and_then(map_jmap_role);
    let kind = if role.is_some() {
        LabelKind::System
    } else {
        LabelKind::User
    };
    let unread_count = value
        .get("unreadEmails")
        .and_then(Value::as_u64)
        .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX));
    let total_count = value
        .get("totalEmails")
        .and_then(Value::as_u64)
        .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX));

    Ok(Label {
        id: LabelId::from_scoped_provider_id(account_id, "jmap", provider_id),
        account_id: account_id.clone(),
        name,
        kind,
        color: None,
        provider_id: provider_id.to_string(),
        unread_count,
        total_count,
        role,
    })
}

/// Map an RFC 8621 mailbox role string onto [`Role`].
pub fn map_jmap_role(raw: &str) -> Option<Role> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "inbox" => Some(Role::Inbox),
        "sent" => Some(Role::Sent),
        "drafts" => Some(Role::Drafts),
        "trash" => Some(Role::Trash),
        "junk" => Some(Role::Spam),
        "archive" => Some(Role::Archive),
        "all" => Some(Role::AllMail),
        "important" => Some(Role::Important),
        "flagged" => Some(Role::Starred),
        _ => None,
    }
}

/// Parse one JMAP `Email` JSON object into a [`SyncedMessage`].
///
/// `mailbox_roles` maps JMAP mailbox IDs to their discovered [`Role`] so
/// mailbox membership also sets system flags (`SENT`, `DRAFT`, `TRASH`,
/// `SPAM`, `ARCHIVED`).
pub fn parse_email(
    account_id: &AccountId,
    value: &Value,
    mailbox_roles: &HashMap<String, Role>,
) -> Result<SyncedMessage, MxrError> {
    let provider_id = value
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| MxrError::Provider("JMAP Email missing id".to_string()))?;

    let message_id = MessageId::from_scoped_provider_id(account_id, "jmap", provider_id);
    let raw_thread_id = value
        .get("threadId")
        .and_then(Value::as_str)
        .filter(|tid| !tid.is_empty())
        .unwrap_or(provider_id);
    let thread_id = ThreadId::from_scoped_provider_id(account_id, "jmap", raw_thread_id);

    let from_list = parse_jmap_address_list(value.get("from"));
    let from = from_list.into_iter().next().unwrap_or_else(|| Address {
        name: None,
        email: "unknown@unknown".to_string(),
    });
    let to = parse_jmap_address_list(value.get("to"));
    let cc = parse_jmap_address_list(value.get("cc"));
    let bcc = parse_jmap_address_list(value.get("bcc"));
    let reply_to = parse_jmap_address_list(value.get("replyTo"));

    let message_id_header = parse_single_message_id(value.get("messageId"));
    let in_reply_to = parse_single_message_id(value.get("inReplyTo"));
    let references = parse_message_id_list(value.get("references"));

    let mut flags = MessageFlags::empty();
    let mut keywords = BTreeSet::new();
    if let Some(kw_map) = value.get("keywords").and_then(Value::as_object) {
        for (key, active) in kw_map {
            if active.as_bool() != Some(true) {
                continue;
            }
            match key.as_str() {
                "$seen" => flags |= MessageFlags::READ,
                "$flagged" => flags |= MessageFlags::STARRED,
                "$answered" => flags |= MessageFlags::ANSWERED,
                "$draft" => flags |= MessageFlags::DRAFT,
                _ => {
                    keywords.insert(key.clone());
                }
            }
        }
    }

    let mut label_provider_ids = Vec::new();
    if let Some(mb_map) = value.get("mailboxIds").and_then(Value::as_object) {
        for (mailbox_id, active) in mb_map {
            if active.as_bool() != Some(true) {
                continue;
            }
            label_provider_ids.push(mailbox_id.clone());
            if let Some(role) = mailbox_roles.get(mailbox_id) {
                match role {
                    Role::Sent => flags |= MessageFlags::SENT,
                    Role::Drafts => flags |= MessageFlags::DRAFT,
                    Role::Trash => flags |= MessageFlags::TRASH,
                    Role::Spam => flags |= MessageFlags::SPAM,
                    Role::Archive => flags |= MessageFlags::ARCHIVED,
                    _ => {}
                }
            }
        }
    }
    label_provider_ids.sort();

    let (text_plain, text_html) = extract_body_parts(value);
    let calendar = extract_inline_calendar(value);
    let text_plain_source = text_plain.as_ref().map(|_| BodyPartSource::Exact);
    let text_html_source = text_html.as_ref().map(|_| BodyPartSource::Exact);

    let attachments = parse_attachments(account_id, &message_id, provider_id, value);
    let has_attachments = value
        .get("hasAttachment")
        .and_then(Value::as_bool)
        .unwrap_or(!attachments.is_empty());

    let date = parse_jmap_timestamp(value.get("receivedAt"))
        .or_else(|| parse_jmap_timestamp(value.get("sentAt")))
        .unwrap_or_else(Utc::now);

    let subject = value
        .get("subject")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let snippet = value
        .get("preview")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|preview| !preview.is_empty())
        .map(str::to_string)
        .or_else(|| {
            text_plain.as_deref().map(|plain| {
                mxr_core::text::collapse_whitespace(plain)
                    .chars()
                    .take(200)
                    .collect()
            })
        })
        .unwrap_or_default();

    let size_bytes = value.get("size").and_then(Value::as_u64).unwrap_or(0);
    let unsubscribe = text_html
        .as_deref()
        .and_then(mxr_mail_parse::body_unsubscribe_from_html)
        .unwrap_or(UnsubscribeMethod::None);

    let envelope = Envelope {
        id: message_id.clone(),
        account_id: account_id.clone(),
        provider_id: provider_id.to_string(),
        thread_id,
        message_id_header,
        in_reply_to,
        references,
        from,
        to,
        cc,
        bcc,
        subject,
        date,
        flags,
        snippet,
        has_attachments,
        size_bytes,
        unsubscribe,
        link_count: 0,
        body_word_count: 0,
        label_provider_ids,
        keywords,
    };

    let body = MessageBody {
        message_id,
        text_plain,
        text_html,
        attachments,
        fetched_at: Utc::now(),
        metadata: MessageMetadata {
            text_plain_source,
            text_html_source,
            reply_to,
            calendar,
            ..MessageMetadata::default()
        },
    };

    Ok(SyncedMessage {
        envelope,
        body,
        arrival: ArrivalEvidence::default(),
    })
}

/// Normalize a single JMAP message-id string into angle-bracket RFC 5322 form
/// (`<id@host>`) without double-wrapping values that already carry brackets.
pub fn normalize_angle_bracket_id(raw: &str) -> Option<String> {
    let bare = raw
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    if bare.is_empty() {
        return None;
    }
    Some(format!("<{bare}>"))
}

fn parse_single_message_id(value: Option<&Value>) -> Option<String> {
    let val = value?;
    if let Some(arr) = val.as_array() {
        return arr
            .iter()
            .filter_map(Value::as_str)
            .find_map(normalize_angle_bracket_id);
    }
    val.as_str().and_then(normalize_angle_bracket_id)
}

fn parse_message_id_list(value: Option<&Value>) -> Vec<String> {
    let Some(val) = value else {
        return Vec::new();
    };
    if let Some(arr) = val.as_array() {
        return arr
            .iter()
            .filter_map(Value::as_str)
            .filter_map(normalize_angle_bracket_id)
            .collect();
    }
    val.as_str()
        .into_iter()
        .flat_map(str::split_whitespace)
        .filter_map(normalize_angle_bracket_id)
        .collect()
}

pub(crate) fn parse_jmap_address_list(value: Option<&Value>) -> Vec<Address> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string);
        let email = item
            .get("email")
            .and_then(Value::as_str)
            .map_or("", str::trim);
        if email.is_empty() {
            continue;
        }
        if name.is_none() && (email.contains('<') || email.chars().any(char::is_whitespace)) {
            let parsed = mxr_mail_parse::parse_address_list(email);
            if !parsed.is_empty() {
                out.extend(parsed);
                continue;
            }
        }
        out.push(Address {
            name,
            email: email.to_string(),
        });
    }
    out
}

fn extract_body_parts(value: &Value) -> (Option<String>, Option<String>) {
    let Some(body_values) = value.get("bodyValues").and_then(Value::as_object) else {
        return (None, None);
    };
    let text_parts = value.get("textBody").and_then(Value::as_array);
    let html_parts = value.get("htmlBody").and_then(Value::as_array);

    if text_parts.is_none() && html_parts.is_none() {
        let mut keys: Vec<&String> = body_values.keys().collect();
        keys.sort();
        let combined: Vec<&str> = keys
            .into_iter()
            .filter_map(|key| {
                body_values
                    .get(key)
                    .and_then(|entry| entry.get("value"))
                    .and_then(Value::as_str)
            })
            .collect();
        let text_plain = (!combined.is_empty()).then(|| combined.join("\n"));
        return (text_plain, None);
    }

    let text_plain = text_parts.and_then(|parts| {
        collect_parts_text(parts, body_values, |part_type| {
            part_type.is_none_or(|t| {
                t.split(';')
                    .next()
                    .unwrap_or(t)
                    .trim()
                    .eq_ignore_ascii_case("text/plain")
            })
        })
    });
    let text_html = html_parts.and_then(|parts| {
        collect_parts_text(parts, body_values, |part_type| {
            part_type.is_none_or(|t| {
                t.split(';')
                    .next()
                    .unwrap_or(t)
                    .trim()
                    .eq_ignore_ascii_case("text/html")
            })
        })
    });

    (text_plain, text_html)
}

fn extract_inline_calendar(value: &Value) -> Option<mxr_core::CalendarMetadata> {
    let body_values = value.get("bodyValues").and_then(Value::as_object)?;
    for key in ["textBody", "htmlBody", "attachments"] {
        let Some(parts) = value.get(key).and_then(Value::as_array) else {
            continue;
        };
        for part in parts {
            let mime = part
                .get("type")
                .and_then(Value::as_str)
                .map(|t| t.split(';').next().unwrap_or(t).trim().to_ascii_lowercase())
                .unwrap_or_default();
            let name = part
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if mime != "text/calendar" && mime != "application/ics" && !name.ends_with(".ics") {
                continue;
            }
            let Some(part_id) = part.get("partId").and_then(Value::as_str) else {
                continue;
            };
            let Some(text) = body_values
                .get(part_id)
                .and_then(|entry| entry.get("value"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            if let Some(parsed) = mxr_mail_parse::calendar_metadata_from_text(text) {
                return Some(parsed);
            }
        }
    }
    None
}

fn collect_parts_text(
    parts: &[Value],
    body_values: &Map<String, Value>,
    accept_type: impl Fn(Option<&str>) -> bool,
) -> Option<String> {
    let collected: Vec<&str> = parts
        .iter()
        .filter(|part| accept_type(part.get("type").and_then(Value::as_str)))
        .filter_map(|part| part.get("partId").and_then(Value::as_str))
        .filter_map(|part_id| {
            body_values
                .get(part_id)
                .and_then(|entry| entry.get("value"))
                .and_then(Value::as_str)
        })
        .collect();
    (!collected.is_empty()).then(|| collected.join("\n"))
}

fn parse_attachments(
    account_id: &AccountId,
    message_id: &MessageId,
    email_provider_id: &str,
    value: &Value,
) -> Vec<AttachmentMeta> {
    let Some(items) = value.get("attachments").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let provider_att_id = item
            .get("blobId")
            .and_then(Value::as_str)
            .or_else(|| item.get("partId").and_then(Value::as_str))
            .map_or_else(|| format!("part-{idx}"), str::to_string);
        let fallback_name = format!("attachment-{idx}");
        let raw_name = item.get("name").and_then(Value::as_str).unwrap_or("");
        let filename = mxr_core::text::sanitize_attachment_filename(raw_name, &fallback_name);
        let mime_type = item
            .get("type")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .unwrap_or("application/octet-stream")
            .to_string();
        let disposition = match item
            .get("disposition")
            .and_then(Value::as_str)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("inline") => AttachmentDisposition::Inline,
            Some("attachment") => AttachmentDisposition::Attachment,
            _ => AttachmentDisposition::Unspecified,
        };
        let content_id = item.get("cid").and_then(Value::as_str).map(str::to_string);
        let size_bytes = item.get("size").and_then(Value::as_u64).unwrap_or(0);

        out.push(AttachmentMeta {
            id: AttachmentId::from_scoped_provider_id(
                account_id,
                "jmap",
                &format!("{email_provider_id}:{provider_att_id}"),
            ),
            message_id: message_id.clone(),
            filename,
            mime_type,
            disposition,
            content_id,
            content_location: None,
            size_bytes,
            local_path: None,
            provider_id: provider_att_id,
        });
    }
    out
}

pub(crate) fn parse_jmap_timestamp(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let raw = value.and_then(Value::as_str)?;
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mailbox_roles_and_kinds_map_correctly() {
        let account_id = AccountId::new();
        for (jmap_role, expected) in [
            ("inbox", Role::Inbox),
            ("sent", Role::Sent),
            ("drafts", Role::Drafts),
            ("trash", Role::Trash),
            ("junk", Role::Spam),
            ("archive", Role::Archive),
            ("important", Role::Important),
            ("flagged", Role::Starred),
        ] {
            let label = parse_mailbox(
                &account_id,
                &json!({
                    "id": format!("mb-{jmap_role}"),
                    "name": jmap_role,
                    "role": jmap_role,
                    "totalEmails": 12,
                    "unreadEmails": 3
                }),
            )
            .unwrap();
            assert_eq!(label.role, Some(expected));
            assert_eq!(label.kind, LabelKind::System);
            assert_eq!(label.total_count, 12);
            assert_eq!(label.unread_count, 3);
        }

        let user_label = parse_mailbox(
            &account_id,
            &json!({
                "id": "mb-projects",
                "name": "Projects",
                "role": null,
                "totalEmails": 5
            }),
        )
        .unwrap();
        assert_eq!(user_label.role, None);
        assert_eq!(user_label.kind, LabelKind::User);
    }

    #[test]
    fn parse_full_rfc8621_email_with_body_parts_keywords_and_headers() {
        let account_id = AccountId::new();
        let mut roles = HashMap::new();
        roles.insert("mb-inbox".to_string(), Role::Inbox);

        let raw = json!({
            "id": "M123",
            "threadId": "T99",
            "mailboxIds": { "mb-inbox": true, "mb-work": true, "mb-ignored": false },
            "keywords": {
                "$seen": true,
                "$flagged": true,
                "$answered": true,
                "$Forwarded": true,
                "$draft": false
            },
            "messageId": ["abc@example.com"],
            "inReplyTo": ["<parent@example.com>"],
            "references": ["root@example.com", "<parent@example.com>"],
            "from": [{ "name": "Alice Sender", "email": "alice@example.com" }],
            "to": [{ "name": "Bob Reader", "email": "bob@example.com" }],
            "cc": [{ "email": "carol@example.com" }],
            "replyTo": [{ "name": "Reply Desk", "email": "desk@example.com" }],
            "subject": "Quarterly review",
            "receivedAt": "2026-05-01T12:30:00Z",
            "size": 2048,
            "preview": "Short preview",
            "hasAttachment": true,
            "textBody": [{ "partId": "p1", "type": "text/plain" }],
            "htmlBody": [{ "partId": "p2", "type": "text/html" }],
            "bodyValues": {
                "p1": { "value": "Plain text body" },
                "p2": { "value": "<p>HTML body</p>" }
            },
            "attachments": [
                {
                    "blobId": "B1",
                    "partId": "p3",
                    "name": "slides.pdf",
                    "type": "application/pdf",
                    "disposition": "attachment",
                    "size": 1024
                }
            ]
        });

        let synced = parse_email(&account_id, &raw, &roles).unwrap();
        assert_eq!(
            synced.envelope.id,
            MessageId::from_scoped_provider_id(&account_id, "jmap", "M123")
        );
        assert_eq!(
            synced.envelope.thread_id,
            ThreadId::from_scoped_provider_id(&account_id, "jmap", "T99")
        );
        assert_eq!(
            synced.envelope.message_id_header.as_deref(),
            Some("<abc@example.com>")
        );
        assert_eq!(
            synced.envelope.in_reply_to.as_deref(),
            Some("<parent@example.com>")
        );
        assert_eq!(
            synced.envelope.references,
            vec!["<root@example.com>", "<parent@example.com>"]
        );
        assert_eq!(synced.envelope.from.name.as_deref(), Some("Alice Sender"));
        assert_eq!(synced.envelope.from.email, "alice@example.com");
        assert_eq!(synced.body.metadata.reply_to.len(), 1);
        assert_eq!(synced.body.metadata.reply_to[0].email, "desk@example.com");
        assert!(synced.envelope.flags.contains(MessageFlags::READ));
        assert!(synced.envelope.flags.contains(MessageFlags::STARRED));
        assert!(synced.envelope.flags.contains(MessageFlags::ANSWERED));
        assert!(!synced.envelope.flags.contains(MessageFlags::DRAFT));
        assert!(synced.envelope.keywords.contains("$Forwarded"));
        assert_eq!(
            synced.envelope.label_provider_ids,
            vec!["mb-inbox", "mb-work"]
        );
        assert_eq!(synced.body.text_plain.as_deref(), Some("Plain text body"));
        assert_eq!(synced.body.text_html.as_deref(), Some("<p>HTML body</p>"));
        assert_eq!(
            synced.body.metadata.text_plain_source,
            Some(BodyPartSource::Exact)
        );
        assert_eq!(
            synced.body.metadata.text_html_source,
            Some(BodyPartSource::Exact)
        );
        assert_eq!(synced.envelope.snippet, "Short preview");
        assert!(synced.envelope.has_attachments);
        assert_eq!(synced.body.attachments.len(), 1);
        assert_eq!(synced.body.attachments[0].provider_id, "B1");
    }

    #[test]
    fn parse_minimal_jmap_email_handles_rfc5322_from_and_plain_body_values() {
        let account_id = AccountId::new();
        let raw = json!({
            "id": "INBOX:1",
            "threadId": "msg-1@test",
            "mailboxIds": { "INBOX": true },
            "keywords": { "$seen": true },
            "messageId": ["msg-1@test"],
            "subject": "Minimal message",
            "from": [{ "email": "Ada Lovelace <ada@example.test>" }],
            "bodyValues": {
                "2": { "value": "Second part" },
                "1": { "value": "First part" }
            }
        });

        let synced = parse_email(&account_id, &raw, &HashMap::new()).unwrap();
        assert_eq!(synced.envelope.from.name.as_deref(), Some("Ada Lovelace"));
        assert_eq!(synced.envelope.from.email, "ada@example.test");
        assert_eq!(
            synced.envelope.message_id_header.as_deref(),
            Some("<msg-1@test>")
        );
        assert_eq!(
            synced.body.text_plain.as_deref(),
            Some("First part\nSecond part")
        );
        assert_eq!(synced.body.text_html, None);
        assert_eq!(
            synced.body.metadata.text_plain_source,
            Some(BodyPartSource::Exact)
        );
        assert_eq!(synced.envelope.snippet, "First part Second part");
    }

    #[test]
    fn parse_jmap_email_extracts_inline_text_calendar() {
        let account_id = AccountId::new();
        let raw = json!({
            "id": "M-cal-1",
            "threadId": "T-cal-1",
            "mailboxIds": { "INBOX": true },
            "keywords": {},
            "subject": "Quarterly Planning",
            "from": [{ "name": "Alice", "email": "alice@example.test" }],
            "textBody": [
                { "partId": "p1", "type": "text/plain" },
                { "partId": "p2", "type": "text/calendar; method=REQUEST" }
            ],
            "bodyValues": {
                "p1": { "value": "Invite attached." },
                "p2": {
                    "value": "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:jmap-cal-1@example.test\r\nSUMMARY:Quarterly Planning\r\nDTSTART:20260512T090000Z\r\nDTEND:20260512T100000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
                }
            }
        });

        let synced = parse_email(&account_id, &raw, &HashMap::new()).unwrap();
        let cal = synced.body.metadata.calendar.expect("inline calendar");
        assert_eq!(cal.uid.as_deref(), Some("jmap-cal-1@example.test"));
        assert_eq!(cal.summary.as_deref(), Some("Quarterly Planning"));
        assert_eq!(
            cal.starts_at_utc.map(|dt| dt.timestamp()),
            Some(1_778_576_400)
        );
        assert_eq!(
            cal.ends_at_utc.map(|dt| dt.timestamp()),
            Some(1_778_580_000)
        );
    }
}

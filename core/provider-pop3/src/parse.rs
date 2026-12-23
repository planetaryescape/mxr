//! RFC 5322 message and attachment parsing for POP3 responses.

use std::collections::{BTreeSet, HashSet};

use chrono::Utc;
use mail_parser::PartKind;
use mxr_core::error::MxrError;
use mxr_core::id::{AccountId, AttachmentId, MessageId, ThreadId};
use mxr_core::types::{
    system_labels, Address, AttachmentDisposition, AttachmentMeta, BodyPartSource, Envelope,
    MessageBody, MessageFlags, MessageMetadata, SyncedMessage, TextPlainFormat, UnsubscribeMethod,
};
use mxr_core::UnverifiedReason;
use mxr_mail_parse::arrival::{arrival_evidence, VerdictPolicy};
use mxr_mail_parse::{
    body_unsubscribe_from_html, calendar_metadata_from_text, extract_raw_header_block,
    parse_headers_from_raw,
};

use crate::error::Pop3Error;

const MAX_PARSED_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_MIME_PARTS: usize = 512;
const SNIPPET_HTML_SCAN_CAP: usize = 64 * 1024;

/// Parse raw dot-unstuffed RFC 5322 bytes into a [`SyncedMessage`].
pub fn parse_pop3_message(
    raw: &[u8],
    uidl: &str,
    account_id: &AccountId,
) -> Result<SyncedMessage, Pop3Error> {
    let parsed_msg = mail_parser::MessageParser::default()
        .parse(raw)
        .ok_or_else(|| {
            Pop3Error::Parse(format!("failed to parse RFC 5322 message for UIDL {uidl}"))
        })?;
    let raw_headers = extract_raw_header_block(raw).ok_or_else(|| {
        Pop3Error::Parse(format!("missing RFC 5322 header block for UIDL {uidl}"))
    })?;
    let parsed_headers = parse_headers_from_raw(&raw_headers, None)
        .map_err(|err| Pop3Error::Parse(err.to_string()))?;

    let message_id = MessageId::from_scoped_provider_id(account_id, "pop3", uidl);
    let body = parse_message_body(&parsed_msg, parsed_headers.metadata, &message_id);
    let has_attachments = !body.attachments.is_empty();

    let unsubscribe = match parsed_headers.unsubscribe {
        UnsubscribeMethod::None => body
            .text_html
            .as_deref()
            .and_then(body_unsubscribe_from_html)
            .unwrap_or(UnsubscribeMethod::None),
        unsubscribe => unsubscribe,
    };

    let snippet = build_snippet(
        body.text_plain.as_deref(),
        body.text_html.as_deref(),
        &parsed_headers.subject,
    );

    let from = parsed_headers.from.unwrap_or_else(|| {
        tracing::warn!(
            provider_id = %uidl,
            "POP3 message has no parseable From header; using placeholder sender"
        );
        Address {
            name: None,
            email: "unknown@unknown".to_string(),
        }
    });

    let arrival = arrival_evidence(
        VerdictPolicy::Unavailable(UnverifiedReason::NotRecorded),
        &body.metadata.auth_results,
        &from.email,
        None,
    );

    let envelope = Envelope {
        id: message_id,
        account_id: account_id.clone(),
        provider_id: uidl.to_string(),
        thread_id: ThreadId::new(),
        message_id_header: parsed_headers.message_id_header,
        in_reply_to: parsed_headers.in_reply_to,
        references: parsed_headers.references,
        from,
        to: parsed_headers.to,
        cc: parsed_headers.cc,
        bcc: parsed_headers.bcc,
        subject: parsed_headers.subject,
        date: parsed_headers.date,
        flags: MessageFlags::empty(),
        snippet,
        has_attachments,
        size_bytes: raw.len() as u64,
        unsubscribe,
        link_count: 0,
        body_word_count: 0,
        label_provider_ids: vec![system_labels::INBOX.to_string()],
        keywords: BTreeSet::new(),
    };

    Ok(SyncedMessage {
        envelope,
        body,
        arrival,
    })
}

/// Extract decoded bytes for a specific MIME attachment part index from a raw RFC 5322 message.
pub fn extract_attachment_bytes(
    raw: &[u8],
    provider_attachment_id: &str,
) -> Result<Vec<u8>, MxrError> {
    let parsed = mail_parser::MessageParser::default()
        .parse(raw)
        .ok_or_else(|| MxrError::Provider("failed to parse POP3 message".to_string()))?;

    let part_idx: usize = provider_attachment_id.parse().map_err(|_| {
        MxrError::Provider(format!(
            "invalid POP3 attachment ID: {provider_attachment_id}"
        ))
    })?;

    let part =
        parsed.root().parts().nth(part_idx).ok_or_else(|| {
            MxrError::NotFound(format!("POP3 attachment part {part_idx} not found"))
        })?;

    Ok(part.decoded().into_owned())
}

fn parse_message_body(
    msg: &mail_parser::Message<'_>,
    mut metadata: MessageMetadata,
    message_id: &MessageId,
) -> MessageBody {
    let top_level_text_plain_format = metadata.text_plain_format.clone();
    let mut text_plain: Option<String> = None;
    let mut plain_truncated = false;
    let mut seen_alt_text_parents: HashSet<mail_parser::PartId> = HashSet::new();
    let mut text_html = None;
    let mut attachments = Vec::new();
    let mut calendar = None;

    for (idx, part) in msg.root().parts().take(MAX_MIME_PARTS).enumerate() {
        if is_calendar_part(&part) {
            if let Some(text) = part.text() {
                calendar = calendar.or_else(|| calendar_metadata_from_text(&text));
            }
        }

        let disposition = attachment_disposition(&part);
        if is_attachment_part(&part, disposition) {
            let fallback = format!("attachment-{idx}");
            let filename = match part.attachment_name() {
                Some(raw_name) => mxr_core::text::sanitize_attachment_filename(raw_name, &fallback),
                None => fallback,
            };
            let attachment = AttachmentMeta {
                id: AttachmentId::from_provider_id("pop3", &format!("{message_id}:{idx}")),
                message_id: message_id.clone(),
                filename,
                mime_type: part_mime_type(&part),
                disposition,
                content_id: normalize_content_id(part.content_id()),
                content_location: part.content_location().map(str::to_string),
                size_bytes: part.decoded_len() as u64,
                local_path: None,
                provider_id: idx.to_string(),
            };
            if calendar.is_none() && attachment.is_calendar() {
                calendar = mxr_mail_parse::calendar_metadata_from_bytes(&part.decoded());
            }
            attachments.push(attachment);
            continue;
        }

        match part.kind() {
            PartKind::Text if is_calendar_part(&part) => {}
            PartKind::Text => {
                let mut alt_ancestors = Vec::new();
                let mut ancestor = part.parent();
                let mut skip_duplicate_alt = false;
                while let Some(parent) = ancestor {
                    if parent.is_content_type("multipart", "alternative") {
                        if seen_alt_text_parents.contains(&parent.id()) {
                            skip_duplicate_alt = true;
                            break;
                        }
                        alt_ancestors.push(parent.id());
                    }
                    ancestor = parent.parent();
                }
                if skip_duplicate_alt {
                    continue;
                }
                if let Some(text) = part.text() {
                    let part_format = part
                        .content_type()
                        .and_then(parse_text_plain_format_from_content_type)
                        .or_else(|| top_level_text_plain_format.clone());
                    let decoded = match part_format {
                        Some(TextPlainFormat::Flowed { delsp }) => {
                            mxr_mail_parse::decode_format_flowed(&text, delsp)
                        }
                        _ => text.into_owned(),
                    };
                    if decoded.is_empty() {
                        if text_plain.is_none() {
                            if metadata.text_plain_format.is_none() {
                                metadata.text_plain_format = part_format;
                            }
                            metadata.text_plain_source = Some(BodyPartSource::Exact);
                            text_plain = Some(String::new());
                        }
                    } else {
                        seen_alt_text_parents.extend(alt_ancestors);
                        if metadata.text_plain_format.is_none() {
                            metadata.text_plain_format = part_format;
                        }
                        metadata.text_plain_source = Some(BodyPartSource::Exact);
                        let buf = text_plain.get_or_insert_with(String::new);
                        if buf.len() >= MAX_PARSED_BODY_BYTES {
                            if !plain_truncated {
                                plain_truncated = true;
                                tracing::warn!(
                                    %message_id,
                                    "capped oversized POP3 text/plain body at parse limit"
                                );
                            }
                        } else {
                            if !buf.is_empty() {
                                if buf.len() + 2 <= MAX_PARSED_BODY_BYTES {
                                    buf.push_str("\n\n");
                                } else {
                                    if !plain_truncated {
                                        plain_truncated = true;
                                        tracing::warn!(
                                            %message_id,
                                            "capped oversized POP3 text/plain body at parse limit"
                                        );
                                    }
                                    continue;
                                }
                            }
                            let remaining = MAX_PARSED_BODY_BYTES.saturating_sub(buf.len());
                            if decoded.len() > remaining {
                                let mut piece = decoded;
                                mxr_core::text::truncate_to_char_boundary(&mut piece, remaining);
                                buf.push_str(&piece);
                                if !plain_truncated {
                                    plain_truncated = true;
                                    tracing::warn!(
                                        %message_id,
                                        "capped oversized POP3 text/plain body at parse limit"
                                    );
                                }
                            } else {
                                buf.push_str(&decoded);
                            }
                        }
                    }
                }
            }
            PartKind::Html if text_html.is_none() => {
                if let Some(html) = part.text() {
                    let (capped, truncated) = cap_body_string(html.into_owned());
                    if truncated {
                        tracing::warn!(
                            %message_id,
                            "capped oversized POP3 text/html body at parse limit"
                        );
                    }
                    text_html = Some(capped);
                    metadata.text_html_source = Some(BodyPartSource::Exact);
                }
            }
            _ => {}
        }
    }

    if text_plain.as_deref().is_some_and(|t| t.trim().is_empty()) && text_html.is_some() {
        text_plain = None;
        metadata.text_plain_source = None;
        metadata.text_plain_format = None;
    }
    metadata.calendar = calendar;

    MessageBody {
        message_id: message_id.clone(),
        text_plain,
        text_html,
        attachments,
        fetched_at: Utc::now(),
        metadata,
    }
}

fn cap_body_string(mut text: String) -> (String, bool) {
    if text.len() > MAX_PARSED_BODY_BYTES {
        mxr_core::text::truncate_to_char_boundary(&mut text, MAX_PARSED_BODY_BYTES);
        text.shrink_to_fit();
        return (text, true);
    }
    (text, false)
}

fn build_snippet(text_plain: Option<&str>, text_html: Option<&str>, subject: &str) -> String {
    match text_plain.filter(|t| !t.trim().is_empty()) {
        Some(text) => text.chars().take(200).collect(),
        None => match text_html {
            Some(html) => {
                let stripped = strip_html_to_text(html);
                if stripped.is_empty() {
                    subject.chars().take(100).collect()
                } else {
                    stripped.chars().take(200).collect()
                }
            }
            None => subject.chars().take(100).collect(),
        },
    }
}

fn strip_html_to_text(html: &str) -> String {
    let mut end = html.len().min(SNIPPET_HTML_SCAN_CAP);
    while end > 0 && !html.is_char_boundary(end) {
        end -= 1;
    }
    let slice = &html[..end];
    let mut stripped = String::with_capacity(slice.len().min(2048));
    let mut in_tag = false;
    for ch in slice.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    let mut out = String::with_capacity(stripped.len().min(2048));
    let bytes = stripped.as_bytes();
    let mut i = 0;
    let mut prev_ws = true;
    while i < bytes.len() {
        let rest = &stripped[i..];
        let (ch, step) = if bytes[i] == b'&' {
            if rest.starts_with("&nbsp;") {
                (' ', 6)
            } else if rest.starts_with("&lt;") {
                ('<', 4)
            } else if rest.starts_with("&gt;") {
                ('>', 4)
            } else if rest.starts_with("&quot;") {
                ('"', 6)
            } else if rest.starts_with("&#39;") {
                ('\'', 5)
            } else if rest.starts_with("&amp;") {
                ('&', 5)
            } else {
                ('&', 1)
            }
        } else {
            let Some(ch) = rest.chars().next() else {
                break;
            };
            (ch, ch.len_utf8())
        };
        i += step;
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn is_calendar_part(part: &mail_parser::MessagePart<'_>) -> bool {
    part.content_type().is_some_and(|content_type| {
        content_type.ctype().eq_ignore_ascii_case("text")
            && content_type
                .subtype()
                .is_some_and(|subtype| subtype.eq_ignore_ascii_case("calendar"))
    })
}

fn parse_text_plain_format_from_content_type(
    content_type: mail_parser::ContentType<'_>,
) -> Option<TextPlainFormat> {
    if !content_type.ctype().eq_ignore_ascii_case("text")
        || !content_type
            .subtype()
            .unwrap_or_default()
            .eq_ignore_ascii_case("plain")
    {
        return None;
    }

    let delsp = content_type
        .attribute("delsp")
        .is_some_and(|value| value.eq_ignore_ascii_case("yes"));

    match content_type.attribute("format") {
        Some(value) if value.eq_ignore_ascii_case("flowed") => {
            Some(TextPlainFormat::Flowed { delsp })
        }
        _ => Some(TextPlainFormat::Fixed),
    }
}

fn attachment_disposition(part: &mail_parser::MessagePart<'_>) -> AttachmentDisposition {
    match part.content_disposition() {
        Some(disposition) if disposition.is_attachment() => AttachmentDisposition::Attachment,
        Some(disposition) if disposition.is_inline() => AttachmentDisposition::Inline,
        _ if matches!(part.kind(), PartKind::InlineBinary) => AttachmentDisposition::Inline,
        _ => AttachmentDisposition::Unspecified,
    }
}

fn is_attachment_part(
    part: &mail_parser::MessagePart<'_>,
    disposition: AttachmentDisposition,
) -> bool {
    if part.is_multipart() || part.is_message() {
        return false;
    }
    if matches!(disposition, AttachmentDisposition::Attachment) {
        return true;
    }
    if matches!(part.kind(), PartKind::Binary | PartKind::InlineBinary) {
        return true;
    }
    if part.attachment_name().is_some() {
        return true;
    }
    matches!(disposition, AttachmentDisposition::Inline)
        && !part.is_content_type("text", "plain")
        && !part.is_content_type("text", "html")
}

fn part_mime_type(part: &mail_parser::MessagePart<'_>) -> String {
    part.content_type().map_or_else(
        || "application/octet-stream".to_string(),
        |content_type| {
            let subtype = content_type.subtype().unwrap_or("octet-stream");
            format!("{}/{}", content_type.ctype(), subtype)
        },
    )
}

fn normalize_content_id(content_id: Option<&str>) -> Option<String> {
    content_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_string()
        })
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests unwrap fixture setup")]
mod tests {
    use super::*;

    #[test]
    fn parses_multipart_message_with_sanitized_attachment() {
        let raw = concat!(
            "From: Alice <alice@example.com>\r\n",
            "To: Bob <bob@example.com>\r\n",
            "Subject: Quarterly Report\r\n",
            "Date: Tue, 15 Dec 2026 10:00:00 +0000\r\n",
            "Message-ID: <pop3-msg-1@example.com>\r\n",
            "Content-Type: multipart/mixed; boundary=b1\r\n\r\n",
            "--b1\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "Hello Bob, report attached.\r\n",
            "--b1\r\n",
            "Content-Type: application/pdf\r\n",
            "Content-Disposition: attachment; filename=\"../../evil_\u{202e}fdp.pdf\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\n",
            "JVBERi0xLjQK\r\n",
            "--b1--\r\n",
        )
        .as_bytes();

        let account_id = AccountId::new();
        let synced = parse_pop3_message(raw, "uidl-42", &account_id).unwrap();

        assert_eq!(
            synced.envelope.id,
            MessageId::from_scoped_provider_id(&account_id, "pop3", "uidl-42")
        );
        assert_eq!(synced.envelope.provider_id, "uidl-42");
        assert_eq!(synced.envelope.subject, "Quarterly Report");
        assert_eq!(synced.envelope.from.email, "alice@example.com");
        assert_eq!(synced.envelope.flags, MessageFlags::empty());
        assert_eq!(synced.envelope.label_provider_ids, vec!["INBOX"]);
        assert!(synced.envelope.has_attachments);
        assert_eq!(synced.envelope.size_bytes, raw.len() as u64);
        assert_eq!(
            synced.body.text_plain.as_deref().map(str::trim),
            Some("Hello Bob, report attached.")
        );
        assert_eq!(synced.body.attachments.len(), 1);
        assert_eq!(synced.body.attachments[0].filename, "evil_fdp.pdf");

        let attachment_bytes =
            extract_attachment_bytes(raw, &synced.body.attachments[0].provider_id).unwrap();
        assert_eq!(attachment_bytes, b"%PDF-1.4\n");
    }

    #[test]
    fn parses_application_ics_attachment_into_calendar_metadata() {
        let raw = concat!(
            "From: Alice <alice@example.com>\r\n",
            "To: Bob <bob@example.com>\r\n",
            "Subject: Clinic Booking\r\n",
            "Date: Tue, 15 Dec 2026 10:00:00 +0000\r\n",
            "Message-ID: <pop3-ics-1@example.com>\r\n",
            "Content-Type: multipart/mixed; boundary=b2\r\n\r\n",
            "--b2\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "Booking attached.\r\n",
            "--b2\r\n",
            "Content-Type: application/ics; name=\"booking.ics\"\r\n",
            "Content-Disposition: attachment; filename=\"booking.ics\"\r\n\r\n",
            "BEGIN:VCALENDAR\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:pop3-ics-1@example.com\r\n",
            "SUMMARY:Dentist Checkup\r\n",
            "DTSTART:20260512T090000Z\r\n",
            "DTEND:20260512T093000Z\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
            "--b2--\r\n",
        )
        .as_bytes();

        let synced = parse_pop3_message(raw, "uidl-43", &AccountId::new()).unwrap();
        let cal = synced
            .body
            .metadata
            .calendar
            .expect("parsed ics attachment");
        assert_eq!(cal.uid.as_deref(), Some("pop3-ics-1@example.com"));
        assert_eq!(cal.summary.as_deref(), Some("Dentist Checkup"));
        assert_eq!(
            cal.starts_at_utc.map(|dt| dt.timestamp()),
            Some(1_778_576_400)
        );
        assert_eq!(
            cal.ends_at_utc.map(|dt| dt.timestamp()),
            Some(1_778_578_200)
        );
    }
}

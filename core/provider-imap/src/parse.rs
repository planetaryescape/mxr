#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use chrono::{DateTime, TimeZone, Utc};
use mail_parser::PartKind;
use mxr_core::id::{AccountId, AttachmentId, MessageId, ThreadId};
use mxr_core::types::{
    Address, AttachmentDisposition, AttachmentMeta, BodyPartSource, Envelope, MessageBody,
    MessageFlags, SyncedMessage, TextPlainFormat, UnsubscribeMethod,
};
use mxr_core::UnverifiedReason;
use mxr_mail_parse::{
    body_unsubscribe_from_html, calendar_metadata_from_text, extract_raw_header_block,
    parse_headers_from_raw,
};

use crate::error::ImapProviderError;
use crate::folders::format_provider_id;
use crate::types::FetchedMessage;

/// Convert IMAP flag strings into (system bitfield, custom keywords).
///
/// The canonical wire form is `\Seen`, `\Flagged`, etc., but async_imap
/// formats flags via Debug which can strip the backslash — so we accept
/// either form. Custom keywords (anything not matching a known system
/// flag name case-insensitively) are preserved verbatim per RFC 3501
/// §2.3.2: IMAP atoms are case-sensitive on the wire, and round-trip
/// integrity matters more than normalising case.
pub fn flags_and_keywords_from_imap(
    flags: &[String],
) -> (MessageFlags, std::collections::BTreeSet<String>) {
    let mut bits = MessageFlags::empty();
    let mut keywords = std::collections::BTreeSet::new();
    for flag in flags {
        let bare = flag.strip_prefix('\\').unwrap_or(flag);
        let matched = match bare.to_lowercase().as_str() {
            "seen" => {
                bits |= MessageFlags::READ;
                true
            }
            "flagged" => {
                bits |= MessageFlags::STARRED;
                true
            }
            "draft" => {
                bits |= MessageFlags::DRAFT;
                true
            }
            "deleted" => {
                bits |= MessageFlags::TRASH;
                true
            }
            "answered" => {
                bits |= MessageFlags::ANSWERED;
                true
            }
            _ => false,
        };
        if !matched {
            keywords.insert(flag.clone());
        }
    }
    (bits, keywords)
}

pub fn flags_from_imap(flags: &[String]) -> MessageFlags {
    flags_and_keywords_from_imap(flags).0
}

/// Parse an IMAP date string into `DateTime<Utc>`.
/// Handles common RFC 2822 formats and IMAP INTERNALDATE formats.
pub fn parse_imap_date(date_str: &str) -> Result<DateTime<Utc>, ImapProviderError> {
    if let Ok(dt) = DateTime::parse_from_rfc2822(date_str) {
        return Ok(dt.with_timezone(&Utc));
    }

    // Try common IMAP INTERNALDATE format: "01-Jan-2024 12:00:00 +0000"
    if let Ok(dt) = DateTime::parse_from_str(date_str, "%d-%b-%Y %H:%M:%S %z") {
        return Ok(dt.with_timezone(&Utc));
    }

    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(date_str, "%d-%b-%Y %H:%M:%S") {
        return Ok(Utc.from_utc_datetime(&naive));
    }

    Err(ImapProviderError::Parse(format!(
        "Cannot parse date: {date_str}"
    )))
}

pub fn imap_fetch_to_synced_message(
    msg: &FetchedMessage,
    mailbox: &str,
    account_id: &AccountId,
) -> Result<SyncedMessage, ImapProviderError> {
    imap_fetch_from_receiver(msg, mailbox, account_id, ImapReceiver::Generic)
}

/// Configured transport identity, independent of server capability claims.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ImapReceiver {
    Gmail,
    Generic,
}

impl ImapReceiver {
    pub(crate) fn from_config(config: &crate::config::ImapConfig) -> Self {
        if config.use_tls
            && config.port == 993
            && config.host.eq_ignore_ascii_case("imap.gmail.com")
        {
            Self::Gmail
        } else {
            Self::Generic
        }
    }
}

pub fn derive_imap_message_id(
    account_id: &AccountId,
    provider_id: &str,
    gmail_msg_id: Option<u64>,
    message_id_header: Option<&str>,
) -> MessageId {
    if let Some(gm_id) = gmail_msg_id {
        return MessageId::from_scoped_provider_id(account_id, "imap:gm", &gm_id.to_string());
    }
    if let Some(normalized) =
        mxr_core::text::normalize_optional_message_id_header(message_id_header)
    {
        return MessageId::from_scoped_provider_id(account_id, "imap:msgid", &normalized);
    }
    MessageId::from_scoped_provider_id(account_id, "imap", provider_id)
}

pub(crate) fn is_message(found: &FetchedMessage, expected: &Envelope) -> bool {
    let there = found
        .header
        .as_deref()
        .and_then(extract_raw_header_block)
        .and_then(|raw| parse_headers_from_raw(&raw, found.internal_date).ok());
    let named = |header: Option<&str>| mxr_core::text::normalize_optional_message_id_header(header);
    let there_name = there
        .as_ref()
        .and_then(|there| named(there.message_id_header.as_deref()));
    match (there_name, named(expected.message_id_header.as_deref())) {
        (Some(found), Some(expected)) => found == expected,
        (None, None) => {
            found.size.map(u64::from) == Some(expected.size_bytes)
                && there.is_some_and(|there| {
                    let sender = there
                        .from
                        .map_or_else(|| UNKNOWN_SENDER.into(), |from| from.email);
                    there.subject == expected.subject
                        && there.date.timestamp() == expected.date.timestamp()
                        && sender.eq_ignore_ascii_case(&expected.from.email)
                })
        }
        _ => false,
    }
}

const UNKNOWN_SENDER: &str = "unknown@unknown";

pub(crate) fn imap_fetch_from_receiver(
    msg: &FetchedMessage,
    mailbox: &str,
    account_id: &AccountId,
    receiver: ImapReceiver,
) -> Result<SyncedMessage, ImapProviderError> {
    let raw = msg
        .body
        .as_ref()
        .ok_or_else(|| ImapProviderError::Parse("Missing body data in FETCH response".into()))?;

    let provider_id = format_provider_id(mailbox, msg.uid);

    let parsed = mail_parser::MessageParser::default().parse(raw);

    let parsed_msg = parsed.ok_or_else(|| {
        ImapProviderError::Parse(format!(
            "Failed to parse RFC822 message for UID {}",
            msg.uid
        ))
    })?;
    let raw_headers = extract_raw_header_block(raw)
        .ok_or_else(|| ImapProviderError::Parse("Missing RFC822 header block".into()))?;
    let parsed_headers = parse_headers_from_raw(&raw_headers, msg.internal_date)
        .map_err(|err| ImapProviderError::Parse(err.to_string()))?;

    let message_id = derive_imap_message_id(
        account_id,
        &provider_id,
        msg.gmail_msg_id,
        parsed_headers.message_id_header.as_deref(),
    );

    let has_attachments = parsed_msg.attachments().next().is_some();
    let body = parse_message_body(raw, &message_id);
    let unsubscribe = match parsed_headers.unsubscribe {
        UnsubscribeMethod::None => body
            .text_html
            .as_deref()
            .and_then(body_unsubscribe_from_html)
            .unwrap_or(UnsubscribeMethod::None),
        unsubscribe => unsubscribe,
    };
    let snippet = match body.text_plain.as_deref().filter(|t| !t.trim().is_empty()) {
        Some(text) => text.chars().take(200).collect::<String>(),
        None => match body.text_html.as_deref() {
            Some(html) => {
                let stripped = strip_html_to_text(html);
                if stripped.is_empty() {
                    parsed_headers.subject.chars().take(100).collect()
                } else {
                    stripped.chars().take(200).collect::<String>()
                }
            }
            None => parsed_headers.subject.chars().take(100).collect(),
        },
    };

    let (mut flags, keywords) = flags_and_keywords_from_imap(&msg.flags);
    let mut label_provider_ids = if msg.gmail_labels.is_empty() {
        vec![mailbox.to_string()]
    } else {
        let mut labels = Vec::new();
        for label in &msg.gmail_labels {
            if let Some(provider_id) = crate::folders::normalize_gmail_label_provider_id(label) {
                if !labels.iter().any(|existing| existing == &provider_id) {
                    labels.push(provider_id);
                }
            }
        }
        labels
    };
    if label_provider_ids.is_empty() {
        label_provider_ids.push(mailbox.to_string());
    }

    if label_provider_ids
        .iter()
        .any(|label| label.eq_ignore_ascii_case("SENT"))
    {
        flags |= MessageFlags::SENT;
    }
    if label_provider_ids
        .iter()
        .any(|label| label.eq_ignore_ascii_case("TRASH"))
    {
        flags |= MessageFlags::TRASH;
    }
    if label_provider_ids
        .iter()
        .any(|label| label.eq_ignore_ascii_case("SPAM"))
    {
        flags |= MessageFlags::SPAM;
    }

    flags |= mailbox_leaf_flags(mailbox);

    let from = parsed_headers.from.unwrap_or_else(|| {
        tracing::warn!(
            provider_id = %provider_id,
            "IMAP message has no parseable From header; using placeholder sender"
        );
        Address {
            name: None,
            email: UNKNOWN_SENDER.to_string(),
        }
    });

    let envelope = Envelope {
        id: message_id.clone(),
        account_id: account_id.clone(),
        provider_id,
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
        flags,
        snippet,
        has_attachments,
        size_bytes: msg.size.unwrap_or(0) as u64,
        unsubscribe,
        link_count: 0,
        body_word_count: 0,
        label_provider_ids,
        keywords,
    };

    let reason = match receiver {
        ImapReceiver::Gmail => UnverifiedReason::GmailVerdictUnproven,
        ImapReceiver::Generic => UnverifiedReason::ImapGivesNoVerdict,
    };
    let arrival = mxr_core::ArrivalEvidence {
        message_fingerprint: None,
        received_at: None,
        is_live: false,
        sender: mxr_core::SenderCheck::Unverified { reason },
    };
    Ok(SyncedMessage {
        envelope,
        body,
        arrival,
    })
}

const MAX_PARSED_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_MIME_PARTS: usize = 512;
const SNIPPET_HTML_SCAN_CAP: usize = 64 * 1024;

fn cap_body_string(mut s: String) -> (String, bool) {
    if s.len() > MAX_PARSED_BODY_BYTES {
        let mut end = MAX_PARSED_BODY_BYTES;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.shrink_to_fit();
        return (s, true);
    }
    (s, false)
}

pub fn parse_message_body(raw: &[u8], message_id: &MessageId) -> MessageBody {
    let parsed = mail_parser::MessageParser::default().parse(raw);

    match parsed {
        Some(msg) => {
            let raw_headers = extract_raw_header_block(raw);
            let mut metadata = raw_headers
                .as_deref()
                .and_then(|headers| parse_headers_from_raw(headers, None).ok())
                .map(|parsed| parsed.metadata)
                .unwrap_or_default();
            let top_level_text_plain_format = metadata.text_plain_format.clone();
            let mut text_plain: Option<String> = None;
            let mut plain_truncated = false;
            let mut seen_alt_text_parents: std::collections::HashSet<mail_parser::PartId> =
                std::collections::HashSet::new();
            let mut text_html = None;
            let mut attachments = Vec::new();
            let mut calendar = None;
            for (idx, part) in msg.root().parts().take(MAX_MIME_PARTS).enumerate() {
                if let Some(content_type) = part.content_type() {
                    let subtype = content_type.subtype().unwrap_or_default();
                    if content_type.ctype().eq_ignore_ascii_case("text")
                        && subtype.eq_ignore_ascii_case("calendar")
                    {
                        if let Some(text) = part.text() {
                            calendar = calendar.or_else(|| calendar_metadata_from_text(&text));
                        }
                    }
                }

                let disposition = attachment_disposition(&part);
                if is_attachment_part(&part, disposition) {
                    let fallback = format!("attachment-{idx}");
                    let filename = match part.attachment_name() {
                        Some(raw) => mxr_core::text::sanitize_attachment_filename(raw, &fallback),
                        None => fallback,
                    };
                    let attachment = AttachmentMeta {
                        id: AttachmentId::from_provider_id("imap", &format!("{message_id}:{idx}")),
                        message_id: message_id.clone(),
                        filename,
                        mime_type: part_mime_type(&part),
                        disposition,
                        content_id: normalize_content_id(part.content_id()),
                        content_location: part.content_location().map(str::to_string),
                        size_bytes: part.decoded_len() as u64,
                        local_path: None,
                        provider_id: format!("{idx}"),
                    };
                    if calendar.is_none() && attachment.is_calendar() {
                        calendar = mxr_mail_parse::calendar_metadata_from_bytes(&part.decoded());
                    }
                    attachments.push(attachment);
                    continue;
                }

                match part.kind() {
                    // mail_parser reports `text/calendar` as `PartKind::Text`. A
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
                        if let Some(t) = part.text() {
                            let part_format = part
                                .content_type()
                                .and_then(parse_text_plain_format_from_content_type)
                                .or_else(|| top_level_text_plain_format.clone());
                            let decoded = match part_format {
                                Some(TextPlainFormat::Flowed { delsp }) => {
                                    mxr_mail_parse::decode_format_flowed(&t, delsp)
                                }
                                _ => t.into_owned(),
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
                                        tracing::warn!(%message_id, "capped oversized IMAP text/plain body at parse limit");
                                    }
                                } else {
                                    if !buf.is_empty() {
                                        if buf.len() + 2 <= MAX_PARSED_BODY_BYTES {
                                            buf.push_str("\n\n");
                                        } else {
                                            if !plain_truncated {
                                                plain_truncated = true;
                                                tracing::warn!(%message_id, "capped oversized IMAP text/plain body at parse limit");
                                            }
                                            continue;
                                        }
                                    }
                                    let remaining = MAX_PARSED_BODY_BYTES.saturating_sub(buf.len());
                                    if decoded.len() > remaining {
                                        let mut piece = decoded;
                                        mxr_core::text::truncate_to_char_boundary(
                                            &mut piece, remaining,
                                        );
                                        buf.push_str(&piece);
                                        if !plain_truncated {
                                            plain_truncated = true;
                                            tracing::warn!(%message_id, "capped oversized IMAP text/plain body at parse limit");
                                        }
                                    } else {
                                        buf.push_str(&decoded);
                                    }
                                }
                            }
                        }
                    }
                    PartKind::Html if text_html.is_none() => {
                        if let Some(t) = part.text() {
                            let (capped, truncated) = cap_body_string(t.into_owned());
                            if truncated {
                                tracing::warn!(%message_id, "capped oversized IMAP text/html body at parse limit");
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
        None => MessageBody {
            message_id: message_id.clone(),
            text_plain: None,
            text_html: None,
            attachments: vec![],
            fetched_at: Utc::now(),
            metadata: Default::default(),
        },
    }
}

/// Derive SENT/TRASH/SPAM flags from a mailbox name by matching its LEAF
/// segment (last component after `/` or `.`) against curated folder names.
///
/// The previous `mailbox_lower.contains(...)` substring test over-flagged
/// "Unsent Messages"→SENT, "Presentations"→SENT, and "Junk Drawer"→SPAM,
/// while a curated leaf match still catches the real "Sent Items" /
/// "Deleted Items" that the exact special-use block misses.
fn mailbox_leaf_flags(mailbox: &str) -> MessageFlags {
    let mut flags = MessageFlags::empty();
    if crate::folders::is_sent_folder_alias(mailbox, None) {
        flags |= MessageFlags::SENT;
    }
    if crate::folders::is_trash_folder_alias(mailbox, None) {
        flags |= MessageFlags::TRASH;
    }
    if crate::folders::is_spam_folder_alias(mailbox, None) {
        flags |= MessageFlags::SPAM;
    }
    flags
}

fn is_calendar_part(part: &mail_parser::MessagePart<'_>) -> bool {
    part.content_type().is_some_and(|content_type| {
        content_type.ctype().eq_ignore_ascii_case("text")
            && content_type
                .subtype()
                .is_some_and(|subtype| subtype.eq_ignore_ascii_case("calendar"))
    })
}

/// Minimal HTML-to-text reducer for snippet fallback on HTML-only mail.
/// Drops `<...>` tag runs, decodes a handful of common entities, and
/// collapses runs of whitespace. Deliberately tiny and self-contained —
/// this is a preview string, not a full HTML renderer.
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
mod tests {
    use super::*;
    use mxr_test_support::standards_fixture_bytes;

    #[test]
    fn nested_message_parts_do_not_replace_the_outer_body_or_attachments() {
        let raw = concat!(
            "From: sender@example.com\r\n",
            "Content-Type: multipart/mixed; boundary=outer\r\n\r\n",
            "--outer\r\nContent-Type: message/rfc822\r\n\r\n",
            "From: nested@example.com\r\n",
            "Content-Type: multipart/mixed; boundary=inner\r\n\r\n",
            "--inner\r\nContent-Type: text/plain\r\n\r\nNested body\r\n",
            "--inner\r\nContent-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=nested.bin\r\n\r\nNested attachment\r\n",
            "--inner--\r\n",
            "--outer\r\nContent-Type: text/plain\r\n\r\nOuter body\r\n",
            "--outer\r\nContent-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=outer.bin\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nAQID\r\n",
            "--outer--\r\n",
        )
        .as_bytes();
        let body = parse_message_body(raw, &MessageId::new());
        assert_eq!(body.text_plain.as_deref(), Some("Outer body"));
        assert_eq!(body.attachments.len(), 1);
        let attachment = &body.attachments[0];
        assert_eq!(attachment.filename, "outer.bin");
        assert_eq!(attachment.size_bytes, 3);
        assert_eq!(attachment.provider_id, "3");
        let parsed = mail_parser::MessageParser::default().parse(raw).unwrap();
        let part = parsed
            .root()
            .parts()
            .nth(attachment.provider_id.parse().unwrap())
            .unwrap();
        assert_ne!(part.id() as usize, 3);
        assert_eq!(part.decoded().as_ref(), [1, 2, 3]);
    }

    #[test]
    fn flags_from_imap_converts_standard_flags() {
        let flags = flags_from_imap(&[
            "\\Seen".to_string(),
            "\\Flagged".to_string(),
            "\\Draft".to_string(),
            "\\Answered".to_string(),
        ]);
        assert!(flags.contains(MessageFlags::READ));
        assert!(flags.contains(MessageFlags::STARRED));
        assert!(flags.contains(MessageFlags::DRAFT));
        assert!(flags.contains(MessageFlags::ANSWERED));
        assert!(!flags.contains(MessageFlags::TRASH));
    }

    #[test]
    fn alternative_html_first_preserves_exact_plain_and_html_parts() {
        let raw = standards_fixture_bytes("alternative-html-first.eml");
        let account_id = AccountId::new();
        let msg = FetchedMessage {
            uid: 1,
            flags: vec!["\\Seen".into()],
            envelope: None,
            body: Some(raw.clone()),
            header: None,
            size: Some(raw.len() as u32),
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };

        let synced = imap_fetch_to_synced_message(&msg, "INBOX", &account_id).unwrap();
        assert_eq!(
            synced.body.text_plain.as_deref().map(str::trim),
            Some("Plain alternative second.")
        );
        assert!(synced
            .body
            .text_html
            .as_deref()
            .is_some_and(|html| html.contains("<p>HTML first.</p>")));
        assert_eq!(
            synced.body.metadata.text_plain_source,
            Some(BodyPartSource::Exact)
        );
        assert_eq!(
            synced.body.metadata.text_html_source,
            Some(BodyPartSource::Exact)
        );
        assert_eq!(
            synced.body.metadata.text_plain_format,
            Some(TextPlainFormat::Fixed)
        );
    }

    #[test]
    fn nested_multipart_preserves_attachment_metadata() {
        let raw = standards_fixture_bytes("nested-multipart.eml");
        let account_id = AccountId::new();
        let msg = FetchedMessage {
            uid: 3,
            flags: vec!["\\Seen".into()],
            envelope: None,
            body: Some(raw.clone()),
            header: None,
            size: Some(raw.len() as u32),
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };

        let synced = imap_fetch_to_synced_message(&msg, "INBOX", &account_id).unwrap();
        assert_eq!(
            synced.body.text_plain.as_deref().map(str::trim),
            Some("Nested plain body.")
        );
        assert!(synced
            .body
            .text_html
            .as_deref()
            .is_some_and(|html| html.contains("<strong>HTML</strong>")));
        assert_eq!(synced.body.attachments.len(), 1);
        assert_eq!(synced.body.attachments[0].filename, "nested.pdf");
        assert_eq!(
            synced.body.attachments[0].disposition,
            AttachmentDisposition::Attachment
        );
    }

    #[test]
    fn parse_imap_date_rfc2822() {
        let dt = parse_imap_date("Mon, 1 Jan 2024 12:00:00 +0000").unwrap();
        assert_eq!(dt.year(), 2024);
        assert_eq!(dt.month(), 1);
    }

    #[test]
    fn parse_imap_date_internaldate_single_digit_day() {
        // RFC 3501 INTERNALDATE space-pads single-digit days (" 1-Jul-1996");
        // session capture trims the leading space, so the trimmed form must
        // still parse for the fix-8 fallback to work on real servers.
        let dt = parse_imap_date("1-Jul-1996 02:44:25 -0700").unwrap();
        assert_eq!(dt.year(), 1996);
        assert_eq!(dt.month(), 7);
        assert_eq!(dt.day(), 1);
    }

    #[test]
    fn flags_and_keywords_split_system_from_custom() {
        let (bits, keywords) = flags_and_keywords_from_imap(&[
            "\\Seen".to_string(),
            "\\Flagged".to_string(),
            "$Forwarded".to_string(),
            "$Work".to_string(),
        ]);
        assert!(bits.contains(MessageFlags::READ));
        assert!(bits.contains(MessageFlags::STARRED));
        assert!(!bits.contains(MessageFlags::DRAFT));
        assert_eq!(keywords.len(), 2);
        assert!(keywords.contains("$Forwarded"));
        assert!(keywords.contains("$Work"));
    }

    #[test]
    fn synced_message_basic() {
        let account_id = AccountId::new();
        let raw = b"From: Alice <alice@example.com>\r\nTo: bob@example.com\r\nSubject: Test email\r\nDate: Mon, 1 Jan 2024 12:00:00 +0000\r\nMessage-ID: <msg1@example.com>\r\nContent-Type: text/plain\r\n\r\nHello world";
        let msg = FetchedMessage {
            uid: 42,
            flags: vec!["\\Seen".to_string()],
            envelope: None,
            body: Some(raw.to_vec()),
            header: None,
            size: Some(2048),
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };

        let sm = imap_fetch_to_synced_message(&msg, "INBOX", &account_id).unwrap();
        assert_eq!(sm.envelope.provider_id, "INBOX:42");
        assert_eq!(sm.envelope.subject, "Test email");
        assert_eq!(sm.envelope.from.email, "alice@example.com");
        assert_eq!(sm.envelope.to.len(), 1);
        assert_eq!(sm.envelope.to[0].email, "bob@example.com");
        assert!(sm.envelope.flags.contains(MessageFlags::READ));
        assert_eq!(sm.envelope.size_bytes, 2048);
        assert!(sm.body.text_plain.unwrap().contains("Hello world"));
    }

    #[test]
    fn same_imap_mailbox_uid_in_different_accounts_gets_distinct_local_ids() {
        let first_account = AccountId::from_provider_id("imap", "first@example.com");
        let second_account = AccountId::from_provider_id("imap", "second@example.com");
        let raw = b"From: Alice <alice@example.com>\r\nTo: bob@example.com\r\nSubject: Shared UID\r\nContent-Type: text/plain\r\n\r\nHello world";
        let msg = FetchedMessage {
            uid: 42,
            flags: vec!["\\Seen".to_string()],
            envelope: None,
            body: Some(raw.to_vec()),
            header: None,
            size: None,
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };

        let first = imap_fetch_to_synced_message(&msg, "INBOX", &first_account).unwrap();
        let second = imap_fetch_to_synced_message(&msg, "INBOX", &second_account).unwrap();

        assert_eq!(first.envelope.provider_id, "INBOX:42");
        assert_eq!(second.envelope.provider_id, "INBOX:42");
        assert_ne!(first.envelope.id, second.envelope.id);
    }

    #[test]
    fn parse_message_body_multipart() {
        let raw = concat!(
            "From: alice@example.com\r\n",
            "To: bob@example.com\r\n",
            "Subject: Test\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/alternative; boundary=\"boundary1\"\r\n",
            "\r\n",
            "--boundary1\r\n",
            "Content-Type: text/plain\r\n",
            "\r\n",
            "Plain text body\r\n",
            "--boundary1\r\n",
            "Content-Type: text/html\r\n",
            "\r\n",
            "<p>HTML body</p>\r\n",
            "--boundary1--\r\n",
        );
        let msg_id = MessageId::new();
        let body = parse_message_body(raw.as_bytes(), &msg_id);

        assert!(body.text_plain.is_some());
        assert!(body.text_plain.unwrap().contains("Plain text body"));
        assert!(body.text_html.is_some());
        assert!(body.text_html.unwrap().contains("<p>HTML body</p>"));
    }

    #[test]
    fn calendar_only_message_does_not_leak_into_text_plain() {
        let msg_id = MessageId::new();
        let raw = concat!(
            "From: organizer@example.com\r\n",
            "To: me@test.com\r\n",
            "Subject: Invite\r\n",
            "Content-Type: text/calendar; method=REQUEST\r\n",
            "\r\n",
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "BEGIN:VEVENT\r\n",
            "SUMMARY:Sync\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let body = parse_message_body(raw.as_bytes(), &msg_id);
        assert!(
            body.text_plain.is_none(),
            "VCALENDAR text must not leak into text_plain: {:?}",
            body.text_plain
        );
    }

    #[test]
    fn mailbox_leaf_flags_curated_match_avoids_substring_false_positives() {
        assert!(!mailbox_leaf_flags("Unsent Messages").contains(MessageFlags::SENT));
        assert!(!mailbox_leaf_flags("Presentations").contains(MessageFlags::SENT));
        assert!(!mailbox_leaf_flags("Junk Drawer").contains(MessageFlags::SPAM));
        assert!(mailbox_leaf_flags("Sent Items").contains(MessageFlags::SENT));
        assert!(mailbox_leaf_flags("Deleted Items").contains(MessageFlags::TRASH));
        assert!(mailbox_leaf_flags("[Gmail]/Sent Mail").contains(MessageFlags::SENT));
        assert!(mailbox_leaf_flags("INBOX.Junk").contains(MessageFlags::SPAM));
    }

    use chrono::Datelike;
    #[test]
    fn gmail_extensions_on_a_generic_endpoint_do_not_verify_the_sender() {
        let raw = b"From: security@accounts.google.com\r\nTo: user@example.com\r\nSubject: New sign-in\r\nAuthentication-Results: mx.google.com; dmarc=pass header.from=accounts.google.com\r\n\r\nSynthetic";
        let message = FetchedMessage {
            uid: 7,
            flags: vec![],
            envelope: None,
            body: Some(raw.to_vec()),
            header: None,
            size: None,
            internal_date: Some(Utc::now()),
            gmail_labels: vec![],
            gmail_msg_id: Some(123),
            gmail_thread_id: Some(456),
        };
        for (host, tls, reason) in [
            (
                "compatible.example",
                true,
                UnverifiedReason::ImapGivesNoVerdict,
            ),
            (
                "imap.gmail.com.evil.example",
                true,
                UnverifiedReason::ImapGivesNoVerdict,
            ),
            (
                "imap.gmail.com",
                false,
                UnverifiedReason::ImapGivesNoVerdict,
            ),
            (
                "imap.gmail.com",
                true,
                UnverifiedReason::GmailVerdictUnproven,
            ),
        ] {
            let config = serde_json::from_value(serde_json::json!({
                "host": host, "port": 993, "username": "test", "password_ref": "test",
                "use_tls": tls
            }))
            .unwrap();
            let synced = imap_fetch_from_receiver(
                &message,
                "INBOX",
                &AccountId::new(),
                ImapReceiver::from_config(&config),
            )
            .unwrap();
            assert_eq!(
                synced.arrival.sender,
                mxr_core::SenderCheck::Unverified { reason },
                "{host}"
            );
            assert_eq!(synced.arrival.received_at, None);
        }
        let generic = imap_fetch_to_synced_message(&message, "INBOX", &AccountId::new()).unwrap();
        assert_eq!(
            generic.arrival.sender,
            mxr_core::SenderCheck::Unverified {
                reason: UnverifiedReason::ImapGivesNoVerdict,
            }
        );
    }

    #[test]
    fn imap_message_id_stays_stable_across_folder_moves() {
        let account_id = AccountId::from_provider_id("imap", "user@example.com");
        let raw_inbox = b"From: alice@example.com\r\nTo: user@example.com\r\nSubject: Hello\r\nMessage-ID: <Stable.Id@Example.COM>\r\n\r\nBody";
        let raw_archive = b"From: alice@example.com\r\nTo: user@example.com\r\nSubject: Hello\r\nMessage-ID:   <stable.id@example.com> \r\n\r\nBody";

        let inbox_msg = FetchedMessage {
            uid: 42,
            flags: vec!["\\Seen".into()],
            envelope: None,
            body: Some(raw_inbox.to_vec()),
            header: None,
            size: Some(raw_inbox.len() as u32),
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };
        let archive_msg = FetchedMessage {
            uid: 99,
            flags: vec!["\\Seen".into()],
            envelope: None,
            body: Some(raw_archive.to_vec()),
            header: None,
            size: Some(raw_archive.len() as u32),
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };

        let in_inbox = imap_fetch_to_synced_message(&inbox_msg, "INBOX", &account_id).unwrap();
        let in_archive =
            imap_fetch_to_synced_message(&archive_msg, "Archive", &account_id).unwrap();

        assert_eq!(in_inbox.envelope.provider_id, "INBOX:42");
        assert_eq!(in_archive.envelope.provider_id, "Archive:99");
        assert_eq!(in_inbox.envelope.id, in_archive.envelope.id);
        assert_eq!(in_inbox.body.message_id, in_archive.body.message_id);
    }

    #[test]
    fn imap_message_id_prefers_x_gm_msgid_and_falls_back_to_mailbox_uid() {
        let account_id = AccountId::from_provider_id("imap", "user@gmail.com");
        let raw_with_msgid = b"From: a@example.com\r\nTo: b@example.com\r\nSubject: GM\r\nMessage-ID: <one@example.com>\r\n\r\nHi";
        let raw_other_msgid = b"From: a@example.com\r\nTo: b@example.com\r\nSubject: GM\r\nMessage-ID: <two@example.com>\r\n\r\nHi";
        let gm_all_mail = FetchedMessage {
            uid: 10,
            flags: vec![],
            envelope: None,
            body: Some(raw_with_msgid.to_vec()),
            header: None,
            size: None,
            internal_date: None,
            gmail_labels: vec!["\\Inbox".into()],
            gmail_msg_id: Some(987654321),
            gmail_thread_id: Some(111),
        };
        let gm_trash = FetchedMessage {
            uid: 77,
            flags: vec![],
            envelope: None,
            body: Some(raw_other_msgid.to_vec()),
            header: None,
            size: None,
            internal_date: None,
            gmail_labels: vec!["\\Trash".into()],
            gmail_msg_id: Some(987654321),
            gmail_thread_id: Some(111),
        };

        let first =
            imap_fetch_to_synced_message(&gm_all_mail, "[Gmail]/All Mail", &account_id).unwrap();
        let second = imap_fetch_to_synced_message(&gm_trash, "[Gmail]/Trash", &account_id).unwrap();
        assert_eq!(first.envelope.id, second.envelope.id);
        assert_ne!(first.envelope.provider_id, second.envelope.provider_id);

        let raw_no_msgid =
            b"From: a@example.com\r\nTo: b@example.com\r\nSubject: NoMsgId\r\n\r\nHi";
        let fallback_a = FetchedMessage {
            uid: 1,
            flags: vec![],
            envelope: None,
            body: Some(raw_no_msgid.to_vec()),
            header: None,
            size: None,
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };
        let fallback_b = FetchedMessage {
            uid: 2,
            ..fallback_a.clone()
        };
        let fa = imap_fetch_to_synced_message(&fallback_a, "INBOX", &account_id).unwrap();
        let fb = imap_fetch_to_synced_message(&fallback_b, "Archive", &account_id).unwrap();
        assert_ne!(fa.envelope.id, fb.envelope.id);
        assert_eq!(
            fa.envelope.id,
            MessageId::from_scoped_provider_id(&account_id, "imap", "INBOX:1")
        );
    }

    #[test]
    fn sanitizes_path_traversal_and_bidi_attachment_filenames() {
        let raw = concat!(
            "From: hostile@evil.example\r\n",
            "To: user@example.com\r\n",
            "Subject: Hostile filenames\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=\"b\"\r\n",
            "\r\n",
            "--b\r\n",
            "Content-Type: text/plain\r\n\r\nBody\r\n",
            "--b\r\n",
            "Content-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=\"../../.bashrc\"\r\n\r\nAAA\r\n",
            "--b\r\n",
            "Content-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=\"..\\\\..\\\\evil.bat\"\r\n\r\nBBB\r\n",
            "--b\r\n",
            "Content-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=\"/tmp/pwn\"\r\n\r\nCCC\r\n",
            "--b\r\n",
            "Content-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=\"safe.txt\0.exe\"\r\n\r\nDDD\r\n",
            "--b\r\n",
            "Content-Type: application/octet-stream\r\n",
            "Content-Disposition: attachment; filename=\"invoice_\u{202E}fdp.exe\"\r\n\r\nEEE\r\n",
            "--b--\r\n",
        );
        let body = parse_message_body(raw.as_bytes(), &MessageId::new());
        assert_eq!(body.attachments.len(), 5);
        for att in &body.attachments {
            assert!(!att.filename.is_empty());
            assert!(!att.filename.contains(".."));
            assert!(!att.filename.contains('/'));
            assert!(!att.filename.contains('\\'));
            assert!(!att.filename.contains('\0'));
            assert!(!att.filename.contains('\u{202E}'));
        }
        assert_eq!(body.attachments[0].filename, ".bashrc");
        assert_eq!(body.attachments[1].filename, "evil.bat");
        assert_eq!(body.attachments[2].filename, "pwn");
        assert_eq!(body.attachments[3].filename, "safe.txt.exe");
        assert_eq!(body.attachments[4].filename, "invoice_fdp.exe");
    }

    #[test]
    fn decodes_format_flowed_delsp_plain_body() {
        let raw = concat!(
            "From: flowed@example.org\r\n",
            "To: user@example.com\r\n",
            "Subject: Flowed\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: text/plain; charset=utf-8; format=flowed; delsp=yes\r\n",
            "\r\n",
            "This paragraph is soft-wrapped across  \r\n",
            "multiple lines using RFC 3676 flowed  \r\n",
            "formatting.\r\n",
            "\r\n",
            "-- \r\n",
            "Flowed Signature\r\n",
        );
        let body = parse_message_body(raw.as_bytes(), &MessageId::new());
        let plain = body.text_plain.expect("flowed plain body");
        assert!(plain.contains(
            "This paragraph is soft-wrapped across multiple lines using RFC 3676 flowed formatting."
        ));
        assert!(plain.contains("-- \nFlowed Signature"));
    }

    #[test]
    fn empty_text_plain_falls_back_to_html_and_snippet() {
        let raw = concat!(
            "From: rich@example.org\r\n",
            "To: user@example.com\r\n",
            "Subject: Empty plain\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/alternative; boundary=\"alt\"\r\n",
            "\r\n",
            "--alt\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "\r\n",
            "--alt\r\n",
            "Content-Type: text/html; charset=utf-8\r\n",
            "\r\n",
            "<html><body><p>VISIBLE_HTML_FALLBACK</p></body></html>\r\n",
            "--alt--\r\n",
        );
        let fetched = FetchedMessage {
            uid: 9,
            flags: vec![],
            envelope: None,
            body: Some(raw.as_bytes().to_vec()),
            header: None,
            size: Some(raw.len() as u32),
            internal_date: None,
            gmail_labels: vec![],
            gmail_msg_id: None,
            gmail_thread_id: None,
        };
        let synced = imap_fetch_to_synced_message(&fetched, "INBOX", &AccountId::new()).unwrap();
        assert_eq!(synced.body.text_plain, None);
        assert_eq!(synced.body.metadata.text_plain_source, None);
        assert_eq!(synced.body.metadata.text_plain_format, None);
        assert!(synced
            .body
            .text_html
            .as_deref()
            .is_some_and(|html| html.contains("VISIBLE_HTML_FALLBACK")));
        assert!(synced.envelope.snippet.contains("VISIBLE_HTML_FALLBACK"));
    }

    #[test]
    fn multipart_mixed_wrapping_multipart_signed_collects_all_text_parts() {
        let raw = concat!(
            "From: alice@example.org\r\n",
            "To: user@example.com\r\n",
            "Subject: S/MIME wrap\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=\"outer\"\r\n",
            "\r\n",
            "--outer\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "UNSIGNED_OUTER_INJECTION\r\n",
            "--outer\r\n",
            "Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; micalg=sha-256; boundary=\"inner\"\r\n",
            "\r\n",
            "--inner\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "SIGNED_INNER_ONLY\r\n",
            "--inner\r\n",
            "Content-Type: application/pkcs7-signature; name=\"smime.p7s\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "Content-Disposition: attachment; filename=\"smime.p7s\"\r\n",
            "\r\n",
            "AQID\r\n",
            "--inner--\r\n",
            "--outer--\r\n",
        );
        let body = parse_message_body(raw.as_bytes(), &MessageId::new());
        let plain = body.text_plain.expect("combined plain body");
        assert!(plain.contains("UNSIGNED_OUTER_INJECTION"));
        assert!(plain.contains("SIGNED_INNER_ONLY"));
    }

    #[test]
    fn multipart_alternative_picks_single_plain_and_preserves_empty_plain_only() {
        let alt_raw = concat!(
            "From: alice@example.org\r\n",
            "To: user@example.com\r\n",
            "Subject: Two plains\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/alternative; boundary=\"alt\"\r\n",
            "\r\n",
            "--alt\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "original\r\n",
            "--alt\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "replacement\r\n",
            "--alt--\r\n",
        );
        let alt_body = parse_message_body(alt_raw.as_bytes(), &MessageId::new());
        let alt_plain = alt_body.text_plain.expect("plain alternative");
        assert!(alt_plain.contains("original"));
        assert!(!alt_plain.contains("replacement"));

        let empty_flowed = concat!(
            "From: alice@example.org\r\n",
            "To: user@example.com\r\n",
            "Subject: Empty\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: text/plain; charset=utf-8; format=flowed; delsp=yes\r\n",
            "\r\n",
            " \r\n",
        );
        let empty_body = parse_message_body(empty_flowed.as_bytes(), &MessageId::new());
        assert_eq!(empty_body.text_plain.as_deref(), Some(""));
        assert_eq!(
            empty_body.metadata.text_plain_source,
            Some(BodyPartSource::Exact)
        );
    }

    #[test]
    fn parses_application_ics_attachment_into_calendar_metadata() {
        let raw = concat!(
            "From: alice@example.org\r\n",
            "To: user@example.com\r\n",
            "Subject: Invite\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: multipart/mixed; boundary=\"mix\"\r\n\r\n",
            "--mix\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n\r\n",
            "See attached invite.\r\n",
            "--mix\r\n",
            "Content-Type: application/ics; name=\"invite.ics\"\r\n",
            "Content-Disposition: attachment; filename=\"invite.ics\"\r\n\r\n",
            "BEGIN:VCALENDAR\r\n",
            "METHOD:REQUEST\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:imap-ics-1@example.org\r\n",
            "SUMMARY:Design Review\r\n",
            "DTSTART;TZID=Europe/London:20260512T100000\r\n",
            "DURATION:PT45M\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
            "--mix--\r\n",
        );
        let body = parse_message_body(raw.as_bytes(), &MessageId::new());
        let cal = body.metadata.calendar.expect("parsed ics attachment");
        assert_eq!(cal.uid.as_deref(), Some("imap-ics-1@example.org"));
        assert_eq!(cal.summary.as_deref(), Some("Design Review"));
        assert_eq!(
            cal.starts_at_utc.map(|dt| dt.timestamp()),
            Some(1_778_576_400)
        );
        assert_eq!(
            cal.ends_at_utc.map(|dt| dt.timestamp()),
            Some(1_778_579_100)
        );
        assert_eq!(cal.tzid.as_deref(), Some("Europe/London"));
    }
}

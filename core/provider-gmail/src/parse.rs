#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use crate::types::{GmailHeader, GmailMessage, GmailPayload};
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use chrono::{TimeZone, Utc};
use mxr_core::{
    AccountId, Address, AttachmentDisposition, AttachmentId, AttachmentMeta, BodyPartSource,
    CalendarMetadata, Envelope, MessageBody, MessageFlags, MessageId, SyncedMessage,
    TextPlainFormat, ThreadId, UnsubscribeMethod,
};
use mxr_mail_parse::{
    body_unsubscribe_from_html, calendar_metadata_from_text,
    parse_address_list as parse_rfc_address_list, parse_headers_from_pairs,
};
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("Missing required header: {0}")]
    MissingHeader(String),

    #[error("Invalid date: {0}")]
    InvalidDate(String),

    #[error("Decode error: {0}")]
    Decode(String),

    #[error("Invalid headers: {0}")]
    Headers(String),
}

pub fn gmail_message_to_envelope(
    msg: &GmailMessage,
    account_id: &AccountId,
) -> Result<Envelope, ParseError> {
    let headers = msg
        .payload
        .as_ref()
        .and_then(|p| p.headers.as_ref())
        .map_or(&[][..], std::vec::Vec::as_slice);

    let internal_date = parse_internal_date(msg.internal_date.as_deref())?;
    let header_pairs: Vec<(String, String)> = headers
        .iter()
        .map(|header| (header.name.clone(), header.value.clone()))
        .collect();
    let parsed_headers = parse_headers_from_pairs(&header_pairs, internal_date)
        .map_err(|err| ParseError::Headers(err.to_string()))?;
    let body_data = extract_body_data(msg, account_id);

    let label_ids = msg.label_ids.as_deref().unwrap_or(&[]);
    let flags = labels_to_flags(label_ids);
    let has_attachments = check_has_attachments(msg.payload.as_ref());
    let unsubscribe = match parsed_headers.unsubscribe {
        UnsubscribeMethod::None => body_data
            .text_html
            .as_deref()
            .and_then(body_unsubscribe_from_html)
            .unwrap_or(UnsubscribeMethod::None),
        unsubscribe => unsubscribe,
    };

    Ok(Envelope {
        id: MessageId::from_scoped_provider_id(account_id, "gmail", &msg.id),
        account_id: account_id.clone(),
        provider_id: msg.id.clone(),
        thread_id: ThreadId::from_scoped_provider_id(account_id, "gmail", &msg.thread_id),
        message_id_header: parsed_headers.message_id_header,
        in_reply_to: parsed_headers.in_reply_to,
        references: parsed_headers.references,
        from: parsed_headers.from.unwrap_or_else(|| Address {
            name: None,
            email: "unknown@unknown".to_string(),
        }),
        to: parsed_headers.to,
        cc: parsed_headers.cc,
        bcc: parsed_headers.bcc,
        subject: parsed_headers.subject,
        date: internal_date.unwrap_or(parsed_headers.date),
        flags,
        snippet: msg.snippet.clone().unwrap_or_default(),
        has_attachments,
        size_bytes: msg.size_estimate.unwrap_or(0),
        unsubscribe,
        link_count: 0,
        body_word_count: 0,
        label_provider_ids: msg.label_ids.clone().unwrap_or_default(),
        keywords: std::collections::BTreeSet::new(),
    })
}

fn parse_internal_date(
    internal_date: Option<&str>,
) -> Result<Option<chrono::DateTime<Utc>>, ParseError> {
    let Some(internal_date) = internal_date else {
        return Ok(None);
    };

    let millis: i64 = internal_date
        .parse()
        .map_err(|_| ParseError::InvalidDate(internal_date.to_string()))?;
    match Utc.timestamp_millis_opt(millis).single() {
        Some(date) => Ok(Some(date)),
        None => {
            tracing::warn!(
                internal_date,
                "Gmail internalDate out of range; falling back to Date header"
            );
            Ok(None)
        }
    }
}

/// The API exposes RFC message headers, not an attestation that Gmail authored
/// a verdict. Insert/import can preserve supplied headers, and migrated mail's
/// internalDate can come from Date. Do not promote either to trusted evidence.
/// See docs/issues/auto-breakthrough.md for the outstanding receiver boundary.
pub fn gmail_arrival(_msg: &GmailMessage, _from_email: &str) -> mxr_core::ArrivalEvidence {
    mxr_core::ArrivalEvidence {
        message_fingerprint: None,
        received_at: None,
        is_live: false,
        sender: mxr_core::SenderCheck::Unverified {
            reason: mxr_core::UnverifiedReason::GmailVerdictUnproven,
        },
    }
}

pub fn labels_to_flags(label_ids: &[String]) -> MessageFlags {
    let mut flags = MessageFlags::empty();

    // Gmail: absence of UNREAD means the message is read
    let has_unread = label_ids.iter().any(|l| l == "UNREAD");
    if !has_unread {
        flags |= MessageFlags::READ;
    }

    for label in label_ids {
        match label.as_str() {
            "STARRED" => flags |= MessageFlags::STARRED,
            "DRAFT" => flags |= MessageFlags::DRAFT,
            "SENT" => flags |= MessageFlags::SENT,
            "TRASH" => flags |= MessageFlags::TRASH,
            "SPAM" => flags |= MessageFlags::SPAM,
            _ => {}
        }
    }

    flags
}

pub fn apply_answered_flags_in_batch(messages: &mut [SyncedMessage]) {
    let mut by_msg_id: HashMap<String, Vec<usize>> = HashMap::new();
    let mut non_sent_by_thread: HashMap<ThreadId, Vec<(chrono::DateTime<Utc>, usize)>> =
        HashMap::new();

    for (index, message) in messages.iter().enumerate() {
        if let Some(norm) = mxr_core::text::normalize_optional_message_id_header(
            message.envelope.message_id_header.as_deref(),
        ) {
            by_msg_id.entry(norm).or_default().push(index);
        }
        if !message.envelope.flags.contains(MessageFlags::SENT)
            && !message.envelope.flags.contains(MessageFlags::DRAFT)
        {
            non_sent_by_thread
                .entry(message.envelope.thread_id.clone())
                .or_default()
                .push((message.envelope.date, index));
        }
    }

    let mut answered_indices = Vec::new();
    for (reply_idx, message) in messages.iter().enumerate() {
        let flags = message.envelope.flags;
        if !flags.contains(MessageFlags::SENT) || flags.contains(MessageFlags::DRAFT) {
            continue;
        }

        let mut matched: Option<usize> = None;
        let in_reply_to_norm = mxr_core::text::normalize_optional_message_id_header(
            message.envelope.in_reply_to.as_deref(),
        );
        let normalized_refs: Vec<String> = message
            .envelope
            .references
            .iter()
            .filter_map(|reference| {
                mxr_core::text::normalize_optional_message_id_header(Some(reference))
            })
            .collect();

        if let Some(in_reply_to_norm) = in_reply_to_norm.as_deref() {
            if let Some(candidates) = by_msg_id.get(in_reply_to_norm) {
                matched = candidates
                    .iter()
                    .copied()
                    .find(|&idx| {
                        idx != reply_idx
                            && messages[idx].envelope.thread_id == message.envelope.thread_id
                    })
                    .or_else(|| candidates.iter().copied().find(|&idx| idx != reply_idx));
            }
        } else if !normalized_refs.is_empty() {
            for ref_norm in normalized_refs.iter().rev() {
                if let Some(candidates) = by_msg_id.get(ref_norm) {
                    if let Some(found) = candidates
                        .iter()
                        .copied()
                        .find(|&idx| {
                            idx != reply_idx
                                && messages[idx].envelope.thread_id == message.envelope.thread_id
                        })
                        .or_else(|| candidates.iter().copied().find(|&idx| idx != reply_idx))
                    {
                        matched = Some(found);
                        break;
                    }
                }
            }
        } else if let Some(thread_candidates) = non_sent_by_thread.get(&message.envelope.thread_id)
        {
            matched = thread_candidates
                .iter()
                .filter(|&&(date, idx)| idx != reply_idx && date <= message.envelope.date)
                .max_by_key(|&&(date, idx)| (date, idx))
                .map(|&(_, idx)| idx);
        }

        if let Some(parent_idx) = matched {
            answered_indices.push(parent_idx);
        }
    }

    for parent_idx in answered_indices {
        messages[parent_idx]
            .envelope
            .flags
            .insert(MessageFlags::ANSWERED);
    }
}

pub fn parse_list_unsubscribe(headers: &[GmailHeader]) -> UnsubscribeMethod {
    let header_pairs: Vec<(String, String)> = headers
        .iter()
        .map(|header| (header.name.clone(), header.value.clone()))
        .collect();
    parse_headers_from_pairs(&header_pairs, Some(Utc::now()))
        .map_or(UnsubscribeMethod::None, |parsed| parsed.unsubscribe)
}

pub fn parse_address(raw: &str) -> Address {
    parse_rfc_address_list(raw)
        .into_iter()
        .next()
        .unwrap_or_else(|| Address {
            name: None,
            email: raw.trim().to_string(),
        })
}

pub fn parse_address_list(raw: &str) -> Vec<Address> {
    parse_rfc_address_list(raw)
}

/// Decode Gmail's URL-safe base64 (padded or not) into raw bytes.
///
/// Gmail returns each part's ORIGINAL bytes and does not transcode to UTF-8,
/// so the caller must charset-decode before treating the result as text.
fn base64_decode_url_bytes(data: &str) -> Result<Vec<u8>, anyhow::Error> {
    Ok(URL_SAFE_NO_PAD
        .decode(data)
        .or_else(|_| URL_SAFE.decode(data))?)
}

pub fn base64_decode_url(data: &str) -> Result<String, anyhow::Error> {
    let bytes = base64_decode_url_bytes(data)?;
    Ok(String::from_utf8(bytes)?)
}

/// Extract the `charset=` parameter from a Content-Type header value.
///
/// Case-insensitive on both the parameter name and matching; surrounding
/// quotes and whitespace are stripped. Returns `None` when absent or empty so
/// the decoder can fall back to UTF-8.
fn charset_from_content_type(content_type: Option<&str>) -> Option<String> {
    content_type?
        .split(';')
        .skip(1)
        .filter_map(|param| param.split_once('='))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, value)| value.trim().trim_matches('"').trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Decode a base64 body part into text using its declared charset.
///
/// Gmail hands back the part's original bytes (windows-1252, iso-8859-1,
/// shift_jis, …), so a strict UTF-8 decode would drop non-UTF-8 bodies
/// entirely. Unknown/absent charset labels fall back to UTF-8, and malformed
/// sequences decode lossily. Bodies exceeding `MAX_GMAIL_BODY_BYTES` are
/// truncated at a UTF-8 boundary with the returned `bool` set to `true`.
/// Returns `None` only when the base64 itself is invalid.
fn decode_body_part_bounded(data: &str, charset: Option<&str>) -> Option<(String, bool)> {
    const MAX_GMAIL_BODY_B64_BYTES: usize = (MAX_GMAIL_BODY_BYTES / 3 + 1) * 4;
    let (slice, b64_truncated) = if data.len() > MAX_GMAIL_BODY_B64_BYTES {
        let mut end = MAX_GMAIL_BODY_B64_BYTES - (MAX_GMAIL_BODY_B64_BYTES % 4);
        while end > 0 && !data.is_char_boundary(end) {
            end = end.saturating_sub(4);
        }
        (&data[..end], true)
    } else {
        (data, false)
    };
    let bytes = base64_decode_url_bytes(slice).ok()?;
    let encoding = charset
        .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    let (decoded, utf8_truncated) = cap_gmail_body(encoding.decode(&bytes).0.into_owned());
    Some((decoded, b64_truncated || utf8_truncated))
}

fn check_has_attachments(payload: Option<&GmailPayload>) -> bool {
    let mut visited = 0usize;
    check_has_attachments_bounded(payload, 0, &mut visited)
}

fn check_has_attachments_bounded(
    payload: Option<&GmailPayload>,
    depth: usize,
    visited: &mut usize,
) -> bool {
    if depth > MAX_GMAIL_MIME_DEPTH || *visited >= MAX_GMAIL_MIME_PARTS {
        return true;
    }
    let payload = match payload {
        Some(p) => p,
        None => return false,
    };
    *visited += 1;
    let mime = payload
        .mime_type
        .as_deref()
        .unwrap_or("application/octet-stream");
    if is_attachment_part(payload, mime, payload_disposition(payload)) {
        return true;
    }

    if let Some(ref parts) = payload.parts {
        for part in parts {
            if check_has_attachments_bounded(Some(part), depth + 1, visited) {
                return true;
            }
        }
    }

    false
}

#[derive(Debug, Default)]
struct ExtractedBodyData {
    text_plain: Option<String>,
    text_plain_truncated: bool,
    text_html: Option<String>,
    text_html_truncated: bool,
    text_plain_format: Option<TextPlainFormat>,
    attachments: Vec<AttachmentMeta>,
    calendar: Option<mxr_core::types::CalendarMetadata>,
}

pub fn extract_body(msg: &GmailMessage) -> (Option<String>, Option<String>, Vec<AttachmentMeta>) {
    let account_id = AccountId::from_provider_id("gmail", "legacy");
    let body_data = extract_body_data(msg, &account_id);
    (
        body_data.text_plain,
        body_data.text_html,
        body_data.attachments,
    )
}

fn extract_body_data(msg: &GmailMessage, account_id: &AccountId) -> ExtractedBodyData {
    let mut data = ExtractedBodyData::default();
    if let Some(ref payload) = msg.payload {
        let mut remaining_parts = MAX_GMAIL_MIME_PARTS;
        walk_parts(
            payload,
            &msg.id,
            account_id,
            "0",
            0,
            &mut remaining_parts,
            &mut data,
        );
    }
    if data
        .text_plain
        .as_deref()
        .is_some_and(|t| t.trim().is_empty())
        && data.text_html.is_some()
    {
        data.text_plain = None;
        data.text_plain_format = None;
    }
    data
}

const MAX_GMAIL_MIME_DEPTH: usize = 32;
const MAX_GMAIL_MIME_PARTS: usize = 512;
const MAX_GMAIL_BODY_BYTES: usize = 4 * 1024 * 1024;

fn cap_gmail_body(mut s: String) -> (String, bool) {
    if s.len() > MAX_GMAIL_BODY_BYTES {
        let mut end = MAX_GMAIL_BODY_BYTES;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.shrink_to_fit();
        return (s, true);
    }
    (s, false)
}

fn walk_parts(
    payload: &GmailPayload,
    provider_msg_id: &str,
    account_id: &AccountId,
    part_path: &str,
    depth: usize,
    remaining_parts: &mut usize,
    body_data: &mut ExtractedBodyData,
) {
    if depth > MAX_GMAIL_MIME_DEPTH || *remaining_parts == 0 {
        return;
    }
    *remaining_parts -= 1;
    let mime = payload
        .mime_type
        .as_deref()
        .unwrap_or("application/octet-stream");
    let disposition = payload_disposition(payload);
    let filename = payload.filename.as_ref().filter(|value| !value.is_empty());
    let provider_id = payload
        .body
        .as_ref()
        .and_then(|body| body.attachment_id.clone())
        .unwrap_or_else(|| part_path.to_string());
    let content_id =
        normalize_content_id(find_header_value(payload.headers.as_deref(), "Content-ID"));
    let content_location =
        find_header_value(payload.headers.as_deref(), "Content-Location").map(str::to_string);
    let is_attachment = is_attachment_part(payload, mime, disposition);

    if is_attachment {
        let fallback = format!("attachment-{part_path}");
        let sanitized_filename = match filename {
            Some(raw) => mxr_core::text::sanitize_attachment_filename(raw, &fallback),
            None => fallback,
        };
        body_data.attachments.push(AttachmentMeta {
            id: AttachmentId::from_scoped_provider_id(
                account_id,
                "gmail",
                &format!("{provider_msg_id}:{provider_id}"),
            ),
            message_id: MessageId::from_scoped_provider_id(account_id, "gmail", provider_msg_id),
            filename: sanitized_filename,
            mime_type: mime.to_string(),
            disposition,
            content_id,
            content_location,
            size_bytes: payload.body.as_ref().and_then(|b| b.size).unwrap_or(0),
            local_path: None,
            provider_id,
        });
    }

    let decode_text = || {
        let charset = charset_from_content_type(find_header_value(
            payload.headers.as_deref(),
            "Content-Type",
        ));
        payload
            .body
            .as_ref()
            .and_then(|body| body.data.as_deref())
            .and_then(|data| decode_body_part_bounded(data, charset.as_deref()))
    };

    match mime {
        "text/plain" if body_data.text_plain.is_none() && !is_attachment => {
            if let Some((decoded, truncated)) = decode_text() {
                let format =
                    parse_text_plain_format_from_payload(payload).or(Some(TextPlainFormat::Fixed));
                let decoded = match format {
                    Some(TextPlainFormat::Flowed { delsp }) => {
                        mxr_mail_parse::decode_format_flowed(&decoded, delsp)
                    }
                    _ => decoded,
                };
                body_data.text_plain = Some(decoded);
                body_data.text_plain_truncated = truncated;
                body_data.text_plain_format = format;
            }
        }
        "text/html" if body_data.text_html.is_none() && !is_attachment => {
            if let Some((decoded, truncated)) = decode_text() {
                body_data.text_html = Some(decoded);
                body_data.text_html_truncated = truncated;
            }
        }
        "text/calendar" if body_data.calendar.is_none() => {
            if let Some((decoded, _)) = decode_text() {
                body_data.calendar = calendar_metadata_from_text(&decoded);
            }
        }
        _ => {}
    }

    if let Some(ref parts) = payload.parts {
        for (index, part) in parts.iter().enumerate() {
            walk_parts(
                part,
                provider_msg_id,
                account_id,
                &format!("{part_path}.{index}"),
                depth + 1,
                remaining_parts,
                body_data,
            );
        }
    }
}

pub fn extract_message_body_for_account(msg: &GmailMessage, account_id: &AccountId) -> MessageBody {
    let header_pairs: Vec<(String, String)> = msg
        .payload
        .as_ref()
        .and_then(|payload| payload.headers.as_ref())
        .map(|headers| {
            headers
                .iter()
                .map(|header| (header.name.clone(), header.value.clone()))
                .collect()
        })
        .unwrap_or_default();
    let parsed_headers = parse_headers_from_pairs(&header_pairs, Some(Utc::now())).ok();
    let body_data = extract_body_data(msg, account_id);
    let mut metadata = parsed_headers
        .map(|parsed| parsed.metadata)
        .unwrap_or_default();
    metadata.calendar = body_data.calendar.clone();
    metadata.text_plain_format = if body_data.text_plain.is_some() {
        body_data.text_plain_format.or(metadata.text_plain_format)
    } else {
        None
    };
    if body_data.text_plain_truncated || body_data.text_html_truncated {
        tracing::warn!(
            provider_msg_id = %msg.id,
            plain_truncated = body_data.text_plain_truncated,
            html_truncated = body_data.text_html_truncated,
            "capped oversized Gmail message body at parse limit"
        );
    }
    metadata.text_plain_source = body_data.text_plain.as_ref().map(|_| BodyPartSource::Exact);
    metadata.text_html_source = body_data.text_html.as_ref().map(|_| BodyPartSource::Exact);
    MessageBody {
        message_id: MessageId::from_scoped_provider_id(account_id, "gmail", &msg.id),
        text_plain: body_data.text_plain,
        text_html: body_data.text_html,
        attachments: body_data.attachments,
        fetched_at: Utc::now(),
        metadata,
    }
}

pub fn extract_message_body(msg: &GmailMessage) -> MessageBody {
    let account_id = AccountId::from_provider_id("gmail", "legacy");
    extract_message_body_for_account(msg, &account_id)
}

pub(crate) fn is_part_position(provider_attachment_id: &str) -> bool {
    provider_attachment_id
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
}

pub(crate) fn attachment_part<'a>(
    message: &'a GmailMessage,
    position: &str,
) -> Option<&'a GmailPayload> {
    let root = message.payload.as_ref()?;
    if position.is_empty() {
        return only_attachment_without_token(root);
    }
    let mut steps = position.split('.');
    if steps.next() != Some("0") {
        return None;
    }
    steps
        .try_fold(root, |part, step| {
            part.parts.as_ref()?.get(step.parse::<usize>().ok()?)
        })
        .filter(|part| is_attachment(part))
}

fn only_attachment_without_token(root: &GmailPayload) -> Option<&GmailPayload> {
    let mut found = None;
    let mut pending = vec![root];
    while let Some(part) = pending.pop() {
        let has_token = part
            .body
            .as_ref()
            .is_some_and(|body| body.attachment_id.is_some());
        if !has_token && is_attachment(part) && found.replace(part).is_some() {
            return None;
        }
        pending.extend(part.parts.iter().flatten());
    }
    found
}

fn is_attachment(payload: &GmailPayload) -> bool {
    let mime = payload
        .mime_type
        .as_deref()
        .unwrap_or("application/octet-stream");
    is_attachment_part(payload, mime, payload_disposition(payload))
}

fn is_attachment_part(
    payload: &GmailPayload,
    mime: &str,
    disposition: AttachmentDisposition,
) -> bool {
    if mime.starts_with("multipart/") {
        return false;
    }

    if payload
        .body
        .as_ref()
        .and_then(|body| body.attachment_id.as_ref())
        .is_some()
    {
        return true;
    }

    if payload
        .filename
        .as_ref()
        .is_some_and(|value| !value.is_empty())
    {
        return true;
    }

    matches!(disposition, AttachmentDisposition::Attachment)
        || (matches!(disposition, AttachmentDisposition::Inline)
            && mime != "text/plain"
            && mime != "text/html")
}

fn payload_disposition(payload: &GmailPayload) -> AttachmentDisposition {
    match find_header_value(payload.headers.as_deref(), "Content-Disposition") {
        Some(value)
            if value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("attachment") =>
        {
            AttachmentDisposition::Attachment
        }
        Some(value)
            if value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("inline") =>
        {
            AttachmentDisposition::Inline
        }
        _ => AttachmentDisposition::Unspecified,
    }
}

fn find_header_value<'a>(headers: Option<&'a [GmailHeader]>, name: &str) -> Option<&'a str> {
    headers?
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str())
}

pub(crate) fn calendar_metadata_from_attachment_bytes(bytes: &[u8]) -> Option<CalendarMetadata> {
    let text = std::str::from_utf8(bytes).ok()?;
    calendar_metadata_from_text(text)
}

fn parse_text_plain_format_from_payload(payload: &GmailPayload) -> Option<TextPlainFormat> {
    let content_type = find_header_value(payload.headers.as_deref(), "Content-Type")?;
    let media_type = content_type.split(';').next()?.trim();
    if !media_type.eq_ignore_ascii_case("text/plain") {
        return None;
    }

    let mut flowed = false;
    let mut delsp = false;
    for param in content_type.split(';').skip(1) {
        if let Some((key, value)) = param.split_once('=') {
            let key = key.trim();
            let value = value.trim().trim_matches('"').trim();
            if key.eq_ignore_ascii_case("format") && value.eq_ignore_ascii_case("flowed") {
                flowed = true;
            } else if key.eq_ignore_ascii_case("delsp") && value.eq_ignore_ascii_case("yes") {
                delsp = true;
            }
        }
    }

    if flowed {
        Some(TextPlainFormat::Flowed { delsp })
    } else {
        Some(TextPlainFormat::Fixed)
    }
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
    use crate::types::GmailBody;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use chrono::Datelike;

    fn make_headers(pairs: &[(&str, &str)]) -> Vec<GmailHeader> {
        pairs
            .iter()
            .map(|(n, v)| GmailHeader {
                name: n.to_string(),
                value: v.to_string(),
            })
            .collect()
    }

    fn make_test_message() -> GmailMessage {
        GmailMessage {
            raw: None,
            id: "msg-001".to_string(),
            thread_id: "thread-001".to_string(),
            label_ids: Some(vec!["INBOX".to_string(), "UNREAD".to_string()]),
            snippet: Some("Hello world preview".to_string()),
            history_id: Some("12345".to_string()),
            internal_date: Some("1700000000000".to_string()),
            size_estimate: Some(2048),
            payload: Some(GmailPayload {
                mime_type: Some("text/plain".to_string()),
                headers: Some(make_headers(&[
                    ("From", "Alice <alice@example.com>"),
                    ("To", "Bob <bob@example.com>"),
                    ("Subject", "Test email"),
                    ("Message-ID", "<test123@example.com>"),
                    ("In-Reply-To", "<prev@example.com>"),
                    ("References", "<first@example.com> <prev@example.com>"),
                ])),
                body: Some(GmailBody {
                    attachment_id: None,
                    size: Some(100),
                    data: None,
                }),
                parts: None,
                filename: None,
            }),
        }
    }

    #[test]
    fn parse_gmail_message_to_envelope() {
        let msg = make_test_message();
        let account_id = AccountId::from_provider_id("gmail", "test-account");
        let env = gmail_message_to_envelope(&msg, &account_id).unwrap();

        assert_eq!(env.provider_id, "msg-001");
        assert_eq!(env.from.email, "alice@example.com");
        assert_eq!(env.from.name, Some("Alice".to_string()));
        assert_eq!(env.to.len(), 1);
        assert_eq!(env.to[0].email, "bob@example.com");
        assert_eq!(env.subject, "Test email");
        assert_eq!(
            env.message_id_header,
            Some("<test123@example.com>".to_string())
        );
        assert_eq!(env.in_reply_to, Some("<prev@example.com>".to_string()));
        assert_eq!(env.references.len(), 2);
        assert_eq!(env.snippet, "Hello world preview");
        assert_eq!(env.size_bytes, 2048);
        assert_eq!(
            env.date,
            Utc.timestamp_millis_opt(1_700_000_000_000)
                .single()
                .unwrap()
        );
        assert!(!env.flags.contains(MessageFlags::READ));
        assert_eq!(
            env.id,
            MessageId::from_scoped_provider_id(&account_id, "gmail", "msg-001")
        );
        assert_eq!(
            env.thread_id,
            ThreadId::from_scoped_provider_id(&account_id, "gmail", "thread-001")
        );
    }

    #[test]
    fn same_gmail_provider_id_is_distinct_across_accounts() {
        let msg = make_test_message();
        let first_account = AccountId::from_provider_id("gmail", "first@example.com");
        let second_account = AccountId::from_provider_id("gmail", "second@example.com");

        let first = gmail_message_to_envelope(&msg, &first_account).unwrap();
        let second = gmail_message_to_envelope(&msg, &second_account).unwrap();

        assert_eq!(first.provider_id, second.provider_id);
        assert_ne!(first.account_id, second.account_id);
        assert_ne!(first.id, second.id);
        assert_ne!(first.thread_id, second.thread_id);
    }

    #[test]
    fn parse_list_unsubscribe_mailto() {
        let headers = make_headers(&[("List-Unsubscribe", "<mailto:unsub@example.com>")]);
        let result = parse_list_unsubscribe(&headers);
        assert!(matches!(
            result,
            UnsubscribeMethod::Mailto { ref address, .. } if address == "unsub@example.com"
        ));
    }

    #[test]
    fn labels_to_flags_all_combinations() {
        let flags = labels_to_flags(&["INBOX".to_string()]);
        assert!(flags.contains(MessageFlags::READ));

        let flags = labels_to_flags(&["UNREAD".to_string()]);
        assert!(!flags.contains(MessageFlags::READ));

        let flags = labels_to_flags(&[
            "STARRED".to_string(),
            "DRAFT".to_string(),
            "SENT".to_string(),
            "TRASH".to_string(),
            "SPAM".to_string(),
        ]);
        assert!(flags.contains(MessageFlags::READ));
        assert!(flags.contains(MessageFlags::STARRED));
        assert!(flags.contains(MessageFlags::DRAFT));
        assert!(flags.contains(MessageFlags::SENT));
        assert!(flags.contains(MessageFlags::TRASH));
        assert!(flags.contains(MessageFlags::SPAM));
    }

    #[test]
    fn parse_list_unsubscribe_multi_uri_prefers_one_click() {
        let headers = make_headers(&[
            (
                "List-Unsubscribe",
                "<mailto:unsub@example.com>, <https://unsub.example.com/oneclick>",
            ),
            ("List-Unsubscribe-Post", "List-Unsubscribe=One-Click"),
        ]);
        let result = parse_list_unsubscribe(&headers);
        assert!(matches!(
            result,
            UnsubscribeMethod::OneClick { ref url } if url == "https://unsub.example.com/oneclick"
        ));
    }

    #[test]
    fn parse_address_list_with_quoted_commas() {
        let addrs = parse_address_list("\"Last, First\" <a@example.com>, Bob <b@example.com>");
        assert_eq!(addrs.len(), 2);
        assert_eq!(addrs[0].name, Some("Last, First".to_string()));
        assert_eq!(addrs[0].email, "a@example.com");
        assert_eq!(addrs[1].email, "b@example.com");
    }

    #[test]
    fn parse_deeply_nested_mime() {
        let msg = GmailMessage {
            raw: None,
            id: "msg-nested".to_string(),
            thread_id: "thread-nested".to_string(),
            label_ids: None,
            snippet: None,
            history_id: None,
            internal_date: None,
            size_estimate: None,
            payload: Some(GmailPayload {
                mime_type: Some("multipart/mixed".to_string()),
                headers: None,
                body: None,
                parts: Some(vec![
                    GmailPayload {
                        mime_type: Some("multipart/alternative".to_string()),
                        headers: None,
                        body: None,
                        parts: Some(vec![
                            GmailPayload {
                                mime_type: Some("text/plain".to_string()),
                                headers: None,
                                body: Some(GmailBody {
                                    attachment_id: None,
                                    size: Some(5),
                                    data: Some("SGVsbG8".to_string()),
                                }),
                                parts: None,
                                filename: None,
                            },
                            GmailPayload {
                                mime_type: Some("text/html".to_string()),
                                headers: None,
                                body: Some(GmailBody {
                                    attachment_id: None,
                                    size: Some(12),
                                    data: Some("PGI-SGVsbG88L2I-".to_string()),
                                }),
                                parts: None,
                                filename: None,
                            },
                        ]),
                        filename: None,
                    },
                    GmailPayload {
                        mime_type: Some("application/pdf".to_string()),
                        headers: None,
                        body: Some(GmailBody {
                            attachment_id: Some("att-001".to_string()),
                            size: Some(50000),
                            data: None,
                        }),
                        parts: None,
                        filename: Some("report.pdf".to_string()),
                    },
                ]),
                filename: None,
            }),
        };

        let (text_plain, text_html, attachments) = extract_body(&msg);
        assert_eq!(text_plain, Some("Hello".to_string()));
        assert!(text_html.is_some());
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].filename, "report.pdf");
        assert_eq!(attachments[0].mime_type, "application/pdf");
        assert_eq!(attachments[0].size_bytes, 50000);
    }

    #[test]
    fn gmail_envelope_prefers_internal_date_over_header_date() {
        let mut msg = make_test_message();
        msg.internal_date = Some("1710495000000".to_string());
        msg.payload.as_mut().unwrap().headers = Some(make_headers(&[
            ("From", "Alice <alice@example.com>"),
            ("To", "Bob <bob@example.com>"),
            ("Subject", "Timestamp sanity"),
            ("Date", "Sun, 15 Jun 2025 09:08:00 +0000"),
        ]));

        let account_id = AccountId::from_provider_id("gmail", "test-account");
        let env = gmail_message_to_envelope(&msg, &account_id).unwrap();

        assert_eq!(
            env.date,
            Utc.timestamp_millis_opt(1_710_495_000_000)
                .single()
                .unwrap()
        );
    }

    #[test]
    fn gmail_envelope_falls_back_to_header_date_when_internal_date_out_of_range() {
        let mut msg = make_test_message();
        msg.internal_date = Some(i64::MAX.to_string());
        msg.payload.as_mut().unwrap().headers = Some(make_headers(&[
            ("From", "Alice <alice@example.com>"),
            ("To", "Bob <bob@example.com>"),
            ("Subject", "Out-of-range internalDate"),
            ("Date", "Sun, 15 Jun 2025 09:08:00 +0000"),
        ]));

        let account_id = AccountId::from_provider_id("gmail", "test-account");
        let env = gmail_message_to_envelope(&msg, &account_id).unwrap();

        assert_eq!(env.date.year(), 2025);
        assert_eq!(env.date.month(), 6);
        assert_eq!(env.date.day(), 15);
    }

    #[test]
    fn extract_message_body_preserves_inline_asset_metadata() {
        let html = r#"<p>Hello <img src="cid:logo@example.com" alt="Logo"></p>"#;
        let msg = GmailMessage {
            raw: None,
            id: "msg-inline".to_string(),
            thread_id: "thread-inline".to_string(),
            label_ids: Some(vec!["INBOX".to_string()]),
            snippet: Some("Hello".to_string()),
            history_id: None,
            internal_date: Some("1700000000000".to_string()),
            size_estimate: Some(1024),
            payload: Some(GmailPayload {
                mime_type: Some("multipart/related".to_string()),
                headers: Some(make_headers(&[
                    ("From", "Alice <alice@example.com>"),
                    ("To", "Bob <bob@example.com>"),
                    ("Subject", "Inline image"),
                ])),
                body: None,
                parts: Some(vec![
                    GmailPayload {
                        mime_type: Some("text/html".to_string()),
                        headers: Some(make_headers(&[(
                            "Content-Type",
                            "text/html; charset=UTF-8",
                        )])),
                        body: Some(GmailBody {
                            attachment_id: None,
                            size: Some(html.len() as u64),
                            data: Some(URL_SAFE_NO_PAD.encode(html.as_bytes())),
                        }),
                        parts: None,
                        filename: None,
                    },
                    GmailPayload {
                        mime_type: Some("image/png".to_string()),
                        headers: Some(make_headers(&[
                            ("Content-Disposition", "inline; filename=\"logo.png\""),
                            ("Content-ID", "<logo@example.com>"),
                            ("Content-Location", "https://example.com/logo.png"),
                        ])),
                        body: Some(GmailBody {
                            attachment_id: Some("att-inline".to_string()),
                            size: Some(256),
                            data: None,
                        }),
                        parts: None,
                        filename: Some("logo.png".to_string()),
                    },
                ]),
                filename: None,
            }),
        };

        let body = extract_message_body(&msg);
        assert!(body
            .text_html
            .as_deref()
            .is_some_and(|value| value.contains("cid:logo@example.com")));
        assert_eq!(body.metadata.text_html_source, Some(BodyPartSource::Exact));
        assert_eq!(body.attachments.len(), 1);

        let attachment = &body.attachments[0];
        assert_eq!(attachment.filename, "logo.png");
        assert_eq!(attachment.disposition, AttachmentDisposition::Inline);
        assert_eq!(attachment.content_id.as_deref(), Some("logo@example.com"));
        assert_eq!(
            attachment.content_location.as_deref(),
            Some("https://example.com/logo.png")
        );
    }

    #[test]
    fn extract_body_handles_padded_gmail_base64_parts() {
        let plain = "Hello from padded plain text";
        let html = "<p>Hello from padded html</p>";
        let msg = GmailMessage {
            raw: None,
            id: "msg-padded".to_string(),
            thread_id: "thread-padded".to_string(),
            label_ids: Some(vec!["INBOX".to_string()]),
            snippet: Some("Hello from padded plain text".to_string()),
            history_id: None,
            internal_date: Some("1700000000000".to_string()),
            size_estimate: Some((plain.len() + html.len()) as u64),
            payload: Some(GmailPayload {
                mime_type: Some("multipart/alternative".to_string()),
                headers: Some(make_headers(&[
                    ("From", "Alice <alice@example.com>"),
                    ("To", "Bob <bob@example.com>"),
                    ("Subject", "Padded body"),
                ])),
                body: Some(GmailBody {
                    attachment_id: None,
                    size: Some((plain.len() + html.len()) as u64),
                    data: None,
                }),
                parts: Some(vec![
                    GmailPayload {
                        mime_type: Some("text/plain".to_string()),
                        headers: Some(make_headers(&[(
                            "Content-Type",
                            "text/plain; charset=UTF-8",
                        )])),
                        body: Some(GmailBody {
                            attachment_id: None,
                            size: Some(plain.len() as u64),
                            data: Some(URL_SAFE.encode(plain.as_bytes())),
                        }),
                        parts: None,
                        filename: None,
                    },
                    GmailPayload {
                        mime_type: Some("text/html".to_string()),
                        headers: Some(make_headers(&[(
                            "Content-Type",
                            "text/html; charset=UTF-8",
                        )])),
                        body: Some(GmailBody {
                            attachment_id: None,
                            size: Some(html.len() as u64),
                            data: Some(URL_SAFE.encode(html.as_bytes())),
                        }),
                        parts: None,
                        filename: None,
                    },
                ]),
                filename: None,
            }),
        };

        let body = extract_message_body(&msg);
        assert_eq!(body.text_plain.as_deref(), Some(plain));
        assert_eq!(body.text_html.as_deref(), Some(html));
        assert_eq!(body.metadata.text_plain_source, Some(BodyPartSource::Exact));
        assert_eq!(body.metadata.text_html_source, Some(BodyPartSource::Exact));
    }

    #[test]
    fn extract_body_decodes_windows_1252_instead_of_dropping() {
        let raw: &[u8] = b"Caf\xe9 co\x92ee";
        let msg = GmailMessage {
            raw: None,
            id: "msg-win1252".to_string(),
            thread_id: "thread-win1252".to_string(),
            label_ids: Some(vec!["INBOX".to_string()]),
            snippet: Some("Café".to_string()),
            history_id: None,
            internal_date: Some("1700000000000".to_string()),
            size_estimate: Some(raw.len() as u64),
            payload: Some(GmailPayload {
                mime_type: Some("text/plain".to_string()),
                headers: Some(make_headers(&[
                    ("From", "Alice <alice@example.com>"),
                    ("To", "Bob <bob@example.com>"),
                    ("Subject", "Windows-1252 body"),
                    ("Content-Type", "text/plain; charset=windows-1252"),
                ])),
                body: Some(GmailBody {
                    attachment_id: None,
                    size: Some(raw.len() as u64),
                    data: Some(URL_SAFE_NO_PAD.encode(raw)),
                }),
                parts: None,
                filename: None,
            }),
        };

        let (text_plain, _, _) = extract_body(&msg);
        let text = text_plain.expect("windows-1252 body must decode, not drop to None");
        assert!(text.contains('é'), "expected decoded é, got {text:?}");
        assert!(
            text.contains('\u{2019}'),
            "expected decoded right single quote, got {text:?}"
        );
        assert_eq!(text, "Café co\u{2019}ee");
    }

    #[test]
    fn sole_supplied_verdict_and_migrated_dates_are_not_receiver_proof() {
        for headers in [
            vec![],
            vec![GmailHeader {
                name: "Authentication-Results".into(),
                value: "mx.google.com; dmarc=pass header.from=accounts.google.com".into(),
            }],
        ] {
            for date in [
                None,
                Some("1793964000000".to_string()),
                Some("1".to_string()),
            ] {
                let message: GmailMessage = serde_json::from_value(serde_json::json!({
                    "id": "synthetic-import", "threadId": "synthetic-thread",
                    "internalDate": date,
                    "payload": {"headers": headers.iter().map(|h| serde_json::json!({
                        "name": h.name, "value": h.value
                    })).collect::<Vec<_>>()}
                }))
                .unwrap();
                let evidence = gmail_arrival(&message, "no-reply@accounts.google.com");
                assert_eq!(
                    evidence.sender,
                    mxr_core::SenderCheck::Unverified {
                        reason: mxr_core::UnverifiedReason::GmailVerdictUnproven,
                    }
                );
                assert_eq!(evidence.received_at, None);
                assert!(!evidence.is_live);
            }
        }
    }

    #[test]
    fn apply_answered_flags_in_batch_marks_replied_gmail_parents_and_ignores_drafts() {
        let account_id = AccountId::from_provider_id("gmail", "me@gmail.com");
        let make_synced = |id: &str,
                           thread_id: &str,
                           date_ms: &str,
                           labels: &[&str],
                           headers: &[(&str, &str)]| {
            let msg = GmailMessage {
                id: id.to_string(),
                thread_id: thread_id.to_string(),
                label_ids: Some(labels.iter().map(|l| (*l).to_string()).collect()),
                snippet: Some("snippet".to_string()),
                history_id: None,
                internal_date: Some(date_ms.to_string()),
                size_estimate: Some(100),
                raw: None,
                payload: Some(GmailPayload {
                    mime_type: Some("text/plain".to_string()),
                    filename: None,
                    headers: Some(
                        headers
                            .iter()
                            .map(|(name, value)| GmailHeader {
                                name: (*name).to_string(),
                                value: (*value).to_string(),
                            })
                            .collect(),
                    ),
                    body: None,
                    parts: None,
                }),
            };
            let envelope = gmail_message_to_envelope(&msg, &account_id).unwrap();
            let body = MessageBody {
                message_id: envelope.id.clone(),
                text_plain: Some("body".to_string()),
                text_html: None,
                attachments: vec![],
                fetched_at: Utc::now(),
                metadata: Default::default(),
            };
            SyncedMessage {
                envelope,
                body,
                arrival: Default::default(),
            }
        };

        let mut messages = vec![
            make_synced(
                "m1",
                "t1",
                "1700000001000",
                &["INBOX"],
                &[
                    ("From", "alice@example.com"),
                    ("To", "me@gmail.com"),
                    ("Message-ID", "<Parent-1@Example.COM>"),
                ],
            ),
            make_synced(
                "m2",
                "t1",
                "1700000002000",
                &["SENT"],
                &[
                    ("From", "me@gmail.com"),
                    ("To", "alice@example.com"),
                    ("Message-ID", "<reply-1@gmail.com>"),
                    ("In-Reply-To", " <parent-1@example.com> "),
                ],
            ),
            make_synced(
                "m3",
                "t2",
                "1700000003000",
                &["INBOX"],
                &[
                    ("From", "bob@example.com"),
                    ("To", "me@gmail.com"),
                    ("Message-ID", "<parent-2@example.com>"),
                ],
            ),
            make_synced(
                "m4",
                "t2",
                "1700000004000",
                &["DRAFT"],
                &[
                    ("From", "me@gmail.com"),
                    ("To", "bob@example.com"),
                    ("In-Reply-To", "<parent-2@example.com>"),
                ],
            ),
            make_synced(
                "m5",
                "t3",
                "1700000005000",
                &["INBOX"],
                &[("From", "carol@example.com"), ("To", "me@gmail.com")],
            ),
            make_synced(
                "m6",
                "t3",
                "1700000006000",
                &["SENT"],
                &[("From", "me@gmail.com"), ("To", "carol@example.com")],
            ),
        ];

        apply_answered_flags_in_batch(&mut messages);

        assert!(messages[0].envelope.flags.contains(MessageFlags::ANSWERED));
        assert!(!messages[1].envelope.flags.contains(MessageFlags::ANSWERED));
        assert!(!messages[2].envelope.flags.contains(MessageFlags::ANSWERED));
        assert!(messages[4].envelope.flags.contains(MessageFlags::ANSWERED));
    }

    #[test]
    fn gmail_sanitizes_filenames_decodes_flowed_and_falls_back_from_empty_plain() {
        let flowed = "Hello soft  \r\nwrapped.\r\n";
        let flowed_msg = GmailMessage {
            raw: None,
            id: "msg-flowed".to_string(),
            thread_id: "t-flowed".to_string(),
            label_ids: Some(vec!["INBOX".to_string()]),
            snippet: None,
            history_id: None,
            internal_date: Some("1700000000000".to_string()),
            size_estimate: Some(128),
            payload: Some(GmailPayload {
                mime_type: Some("multipart/mixed".to_string()),
                headers: Some(make_headers(&[
                    ("From", "alice@example.com"),
                    ("To", "bob@example.com"),
                    ("Subject", "Flowed + hostile attachment"),
                ])),
                body: None,
                parts: Some(vec![
                    GmailPayload {
                        mime_type: Some("text/plain".to_string()),
                        headers: Some(make_headers(&[(
                            "Content-Type",
                            "text/plain; charset=utf-8; format=flowed; delsp=yes",
                        )])),
                        body: Some(GmailBody {
                            attachment_id: None,
                            size: Some(flowed.len() as u64),
                            data: Some(URL_SAFE_NO_PAD.encode(flowed.as_bytes())),
                        }),
                        parts: None,
                        filename: None,
                    },
                    GmailPayload {
                        mime_type: Some("application/octet-stream".to_string()),
                        headers: None,
                        body: Some(GmailBody {
                            attachment_id: Some("att-1".to_string()),
                            size: Some(10),
                            data: None,
                        }),
                        parts: None,
                        filename: Some("../../invoice_\u{202E}fdp.exe".to_string()),
                    },
                ]),
                filename: None,
            }),
        };
        let body = extract_message_body(&flowed_msg);
        assert_eq!(body.text_plain.as_deref(), Some("Hello soft wrapped."));
        assert_eq!(body.attachments.len(), 1);
        assert_eq!(body.attachments[0].filename, "invoice_fdp.exe");

        let empty_plain_msg = GmailMessage {
            raw: None,
            id: "msg-empty-plain".to_string(),
            thread_id: "t-empty".to_string(),
            label_ids: Some(vec!["INBOX".to_string()]),
            snippet: None,
            history_id: None,
            internal_date: Some("1700000000000".to_string()),
            size_estimate: Some(128),
            payload: Some(GmailPayload {
                mime_type: Some("multipart/alternative".to_string()),
                headers: Some(make_headers(&[
                    ("From", "alice@example.com"),
                    ("To", "bob@example.com"),
                    ("Subject", "Empty plain"),
                ])),
                body: None,
                parts: Some(vec![
                    GmailPayload {
                        mime_type: Some("text/plain".to_string()),
                        headers: None,
                        body: Some(GmailBody {
                            attachment_id: None,
                            size: Some(2),
                            data: Some(URL_SAFE_NO_PAD.encode(b"\r\n")),
                        }),
                        parts: None,
                        filename: None,
                    },
                    GmailPayload {
                        mime_type: Some("text/html".to_string()),
                        headers: None,
                        body: Some(GmailBody {
                            attachment_id: None,
                            size: Some(25),
                            data: Some(URL_SAFE_NO_PAD.encode(b"<p>HTML_FALLBACK</p>")),
                        }),
                        parts: None,
                        filename: None,
                    },
                ]),
                filename: None,
            }),
        };
        let empty_body = extract_message_body(&empty_plain_msg);
        assert_eq!(empty_body.text_plain, None);
        assert_eq!(empty_body.metadata.text_plain_source, None);
        assert_eq!(empty_body.metadata.text_plain_format, None);
        assert_eq!(
            empty_body.text_html.as_deref(),
            Some("<p>HTML_FALLBACK</p>")
        );
    }
}

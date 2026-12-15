//! Core IMAP sync, header/MIME decoding, flags, folders, and keywords conformance cases.

use crate::cases::{contains_ascii_ci, decode_base64_std, find_by_msgid, sha256_hex, CaseEnv};
use crate::fixtures::{
    seed_baseline_core, MSG_MALFORMED_MINIMAL, MSG_MISSING_DATE, MSG_MULTIPART_ATTACH,
    MSG_NESTED_RFC822, MSG_PLAIN_1, MSG_RFC2047_ADJACENT_AND_SPLIT, MSG_RFC2047_UTF8,
    MSG_RFC2231_CONTINUATION, MSG_RFC5322_ADDRESS_EDGE, RFC2231_BINARY_PAYLOAD,
    RFC2231_EXPECTED_FILENAME,
};
use crate::mailbox::{normalize_message_id, ImapProfile, ShadowMailboxStore};
use crate::protocol::{DriverCapabilities, MutationAction};
use crate::smtp_server::SmtpProfile;

/// Dispatch a core profile conformance test case.
pub(crate) async fn run(
    case_id: &str,
    _caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "core.initial_sync" => Some(case_initial_sync(driver_cmd).await),
        "core.rfc2047_and_utf8_headers" => Some(case_rfc2047_and_utf8_headers(driver_cmd).await),
        "core.rfc2047_adjacent_whitespace_and_split_utf8" => {
            Some(case_rfc2047_adjacent_whitespace_and_split_utf8(driver_cmd).await)
        }
        "core.multipart_alternative_and_attachments" => {
            Some(case_multipart_alternative_and_attachments(driver_cmd).await)
        }
        "core.rfc2231_continuation_and_attachment_download" => {
            Some(case_rfc2231_continuation_and_attachment_download(driver_cmd).await)
        }
        "core.malformed_and_minimal_mime" => {
            Some(case_malformed_and_minimal_mime(driver_cmd).await)
        }
        "core.rfc5322_groups_comments_and_obsolete_dates" => {
            Some(case_rfc5322_groups_comments_and_obsolete_dates(driver_cmd).await)
        }
        "core.flag_mutations_sync_to_server" => {
            Some(case_flag_mutations_sync_to_server(driver_cmd).await)
        }
        "core.folder_mutations_archive_and_trash" => {
            Some(case_folder_mutations_archive_and_trash(driver_cmd).await)
        }
        "core.folder_move_fallback_without_move_ext" => {
            Some(case_folder_move_fallback_without_move_ext(driver_cmd).await)
        }
        "core.folder_crud_create_rename_delete" => {
            Some(case_folder_crud_create_rename_delete(driver_cmd).await)
        }
        "core.custom_imap_keywords_roundtrip" => {
            Some(case_custom_imap_keywords_roundtrip(driver_cmd).await)
        }
        _ => None,
    }
}

fn server_message_flags(
    store: &ShadowMailboxStore,
    folder: &str,
    message_id: &str,
) -> Result<Vec<String>, String> {
    let snap = store
        .folder_snapshot(folder)
        .ok_or_else(|| format!("server folder `{folder}` not found"))?;
    let want = normalize_message_id(message_id);
    let msg = snap
        .messages
        .iter()
        .find(|m| {
            m.message_id.as_deref().map(normalize_message_id).as_deref() == Some(want.as_str())
        })
        .ok_or_else(|| format!("server folder `{folder}` missing message `{message_id}`"))?;
    Ok(msg.flags.iter().cloned().collect())
}

fn server_folder_contains_msgid(
    store: &ShadowMailboxStore,
    folder: &str,
    message_id: &str,
) -> Result<bool, String> {
    let snap = store
        .folder_snapshot(folder)
        .ok_or_else(|| format!("server folder `{folder}` not found"))?;
    let want = normalize_message_id(message_id);
    Ok(snap.messages.iter().any(|m| {
        m.message_id.as_deref().map(normalize_message_id).as_deref() == Some(want.as_str())
    }))
}

fn has_flag_ci(flags: &[String], target: &str) -> bool {
    flags.iter().any(|f| f.eq_ignore_ascii_case(target))
}

fn is_imap_command(line: &str, command: &str) -> bool {
    let mut parts = line.split_whitespace();
    let _tag = parts.next();
    let Some(first) = parts.next() else {
        return false;
    };
    if first.eq_ignore_ascii_case(command) {
        return true;
    }
    if first.eq_ignore_ascii_case("UID") {
        if let Some(second) = parts.next() {
            return second.eq_ignore_ascii_case(command);
        }
    }
    false
}

async fn case_initial_sync(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        seed_baseline_core(&env.store);
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        if msgs.len() != 3 {
            return Err(format!(
                "expected exactly 3 messages in INBOX, got {}",
                msgs.len()
            ));
        }

        let plain = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing <core-plain-1@conformance.test> in INBOX".to_string())?;
        let utf8 = find_by_msgid(&msgs, "<core-utf8-1@conformance.test>")
            .ok_or_else(|| "missing <core-utf8-1@conformance.test> in INBOX".to_string())?;
        let multi = find_by_msgid(&msgs, "<core-multi-1@conformance.test>")
            .ok_or_else(|| "missing <core-multi-1@conformance.test> in INBOX".to_string())?;

        if !plain.is_unread {
            return Err("expected <core-plain-1@conformance.test> to be unread".to_string());
        }
        if utf8.is_unread {
            return Err("expected <core-utf8-1@conformance.test> (\\Seen) to be read".to_string());
        }
        if !multi.is_unread {
            return Err("expected <core-multi-1@conformance.test> to be unread".to_string());
        }

        let detail = env
            .driver
            .read_message(plain.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;
        if !detail.body_text.contains("Q4 budget figures") {
            return Err(format!(
                "expected body_text to contain `Q4 budget figures`, got: {:?}",
                detail.body_text
            ));
        }
        if !contains_ascii_ci(&detail.from, "alice@example.org") {
            return Err(format!(
                "expected from to contain `alice@example.org`, got: {:?}",
                detail.from
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_rfc2047_and_utf8_headers(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<core-utf8-1@conformance.test>")
            .ok_or_else(|| "missing <core-utf8-1@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.from.contains("Jörg")
            || !detail.from.contains("Müller")
            || !contains_ascii_ci(&detail.from, "jorg@example.de")
            || contains_ascii_ci(&detail.from, "=?UTF-8?")
        {
            return Err(format!(
                "RFC 2047 From decoding failed, got: {:?}",
                detail.from
            ));
        }
        if !detail.subject.contains("Café")
            || !detail.subject.contains("Zürich")
            || contains_ascii_ci(&detail.subject, "=?UTF-8?")
        {
            return Err(format!(
                "RFC 2047 Subject decoding failed, got: {:?}",
                detail.subject
            ));
        }
        if !detail.body_text.contains("Gruß aus Zürich")
            || !detail.body_text.contains("narwholtoken77")
        {
            return Err(format!(
                "Base64 UTF-8 body decoding failed, got: {:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_rfc2047_adjacent_whitespace_and_split_utf8(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_ADJACENT_AND_SPLIT.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:25:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<core-2047-edge@conformance.test>")
            .ok_or_else(|| "missing <core-2047-edge@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if contains_ascii_ci(&detail.subject, "=?UTF-8?") {
            return Err(format!(
                "raw RFC 2047 encoded-word remained in subject: {:?}",
                detail.subject
            ));
        }
        let first_segment = detail.subject.split('/').next().unwrap_or("");
        if !first_segment.contains("HelloWorld") || first_segment.contains("Hello World") {
            return Err(format!(
                "LWSP between adjacent encoded-words was not collapsed before first `/`: {:?}",
                detail.subject
            ));
        }
        if !detail.subject.contains("Hello World") {
            return Err(format!(
                "whitespace between encoded-word and plain text was not preserved: {:?}",
                detail.subject
            ));
        }
        if !detail.subject.contains('🚀') {
            return Err(format!(
                "split 4-byte UTF-8 emoji was not recovered in subject: {:?}",
                detail.subject
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_multipart_alternative_and_attachments(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<core-multi-1@conformance.test>")
            .ok_or_else(|| "missing <core-multi-1@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("2026-42") {
            return Err(format!(
                "expected plain text body to contain `2026-42`, got: {:?}",
                detail.body_text
            ));
        }
        if contains_ascii_ci(&detail.body_text, "<html>")
            || contains_ascii_ci(&detail.body_text, "<b>")
        {
            return Err(format!(
                "expected clean plain text without HTML tags, got: {:?}",
                detail.body_text
            ));
        }
        if !detail
            .attachments
            .iter()
            .any(|a| a.filename == "invoice-2026.pdf")
        {
            return Err(format!(
                "expected attachment `invoice-2026.pdf`, got: {:?}",
                detail.attachments
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_rfc2231_continuation_and_attachment_download(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_RFC2231_CONTINUATION.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:32:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<core-2231-cont@conformance.test>")
            .ok_or_else(|| "missing <core-2231-cont@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail
            .attachments
            .iter()
            .any(|a| a.filename == RFC2231_EXPECTED_FILENAME)
        {
            return Err(format!(
                "expected RFC 2231 attachment `{RFC2231_EXPECTED_FILENAME}`, got: {:?}",
                detail.attachments
            ));
        }

        let downloaded = env
            .driver
            .download_attachment(msg.id.clone(), RFC2231_EXPECTED_FILENAME.to_string())
            .await
            .map_err(|e| format!("download_attachment failed: {e}"))?;
        let bytes = decode_base64_std(&downloaded.data_base64)?;
        let expected_sha = sha256_hex(RFC2231_BINARY_PAYLOAD);
        let actual_sha = sha256_hex(&bytes);
        if bytes.as_slice() != RFC2231_BINARY_PAYLOAD || actual_sha != expected_sha {
            return Err(format!(
                "downloaded attachment bytes mismatch: expected sha256={expected_sha} ({} bytes), got sha256={actual_sha} ({} bytes)",
                RFC2231_BINARY_PAYLOAD.len(),
                bytes.len()
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_malformed_and_minimal_mime(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_MALFORMED_MINIMAL.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:40:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_NESTED_RFC822.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:45:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        if msgs.len() != 2 {
            return Err(format!(
                "expected exactly 2 messages in INBOX (no nested RFC 822 leak), got {}: {:?}",
                msgs.len(),
                msgs
            ));
        }
        if find_by_msgid(&msgs, "<inner-rfc822@conformance.test>").is_some() {
            return Err(
                "inner message/rfc822 `<inner-rfc822@conformance.test>` leaked into INBOX"
                    .to_string(),
            );
        }

        let nested = find_by_msgid(&msgs, "<core-nested-1@conformance.test>")
            .ok_or_else(|| "missing <core-nested-1@conformance.test> in INBOX".to_string())?;
        let minimal = msgs
            .iter()
            .find(|m| {
                m.id != nested.id
                    && (m.message_id.is_none()
                        || contains_ascii_ci(&m.from, "legacy-sender@example.net"))
            })
            .ok_or_else(|| format!("missing minimal header message in INBOX: {msgs:?}"))?;

        let minimal_detail = env
            .driver
            .read_message(minimal.id.clone())
            .await
            .map_err(|e| format!("read_message on minimal failed: {e}"))?;
        if !minimal_detail
            .body_text
            .contains("Body with no Content-Type")
        {
            return Err(format!(
                "minimal message body mismatch: {:?}",
                minimal_detail.body_text
            ));
        }

        let nested_detail = env
            .driver
            .read_message(nested.id.clone())
            .await
            .map_err(|e| format!("read_message on nested failed: {e}"))?;
        if !nested_detail.body_text.contains("Outer wrapper message") {
            return Err(format!(
                "nested message body mismatch: {:?}",
                nested_detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_rfc5322_groups_comments_and_obsolete_dates(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_RFC5322_ADDRESS_EDGE.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 10:10:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MISSING_DATE.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 10:15:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        if msgs.len() != 2 {
            return Err(format!("expected 2 messages in INBOX, got {}", msgs.len()));
        }

        let addr_msg = find_by_msgid(&msgs, "<core-5322-addr@conformance.test>")
            .ok_or_else(|| "missing <core-5322-addr@conformance.test> in INBOX".to_string())?;
        let addr_detail = env
            .driver
            .read_message(addr_msg.id.clone())
            .await
            .map_err(|e| format!("read_message on addr edge failed: {e}"))?;
        if !contains_ascii_ci(&addr_detail.from, "sender@example.org") {
            return Err(format!(
                "expected From to contain `sender@example.org`, got: {:?}",
                addr_detail.from
            ));
        }
        if !addr_detail.subject.contains("RFC 5322 group syntax") {
            return Err(format!(
                "expected Subject to contain `RFC 5322 group syntax`, got: {:?}",
                addr_detail.subject
            ));
        }
        if !addr_detail.body_text.contains("group addresses") {
            return Err(format!(
                "expected body_text to contain `group addresses`, got: {:?}",
                addr_detail.body_text
            ));
        }
        if !addr_detail.cc.is_empty() {
            let has_john = addr_detail
                .cc
                .iter()
                .any(|c| contains_ascii_ci(c, "john@example.org"));
            let has_bob = addr_detail
                .cc
                .iter()
                .any(|c| contains_ascii_ci(c, "bob@example.org"));
            if !has_john || !has_bob {
                return Err(format!(
                    "expected Cc group members `john@example.org` and `bob@example.org`, got: {:?}",
                    addr_detail.cc
                ));
            }
        }

        let no_date_summary = find_by_msgid(&msgs, "<core-no-date@conformance.test>")
            .ok_or_else(|| "missing <core-no-date@conformance.test> in INBOX".to_string())?;
        let no_date_detail = env
            .driver
            .read_message(no_date_summary.id.clone())
            .await
            .map_err(|e| format!("read_message on missing-date failed: {e}"))?;

        let effective_date = no_date_detail
            .date
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                no_date_summary
                    .date
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
        let Some(date_str) = effective_date else {
            return Err(
                "missing date on <core-no-date@conformance.test>; expected fallback to IMAP INTERNALDATE"
                    .to_string(),
            );
        };
        if let Ok(ts) = date_str.parse::<i64>() {
            if !(1_767_225_600..1_798_761_600).contains(&ts) {
                return Err(format!(
                    "expected 2026 INTERNALDATE timestamp fallback, got: {date_str:?}"
                ));
            }
        } else if date_str.contains("1970") || !date_str.contains("2026") {
            return Err(format!(
                "expected non-epoch 2026 INTERNALDATE fallback, got: {date_str:?}"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_flag_mutations_sync_to_server(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let plain = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing <core-plain-1@conformance.test> in INBOX".to_string())?;
        let msg_id = plain.id.clone();

        env.driver
            .mutate(msg_id.clone(), MutationAction::MarkRead)
            .await
            .map_err(|e| format!("MarkRead mutation failed: {e}"))?;
        env.sync().await?;
        let flags = server_message_flags(&env.store, "INBOX", "<core-plain-1@conformance.test>")?;
        if !has_flag_ci(&flags, "\\Seen") {
            return Err(format!(
                "expected server INBOX message to have \\Seen after MarkRead, got: {flags:?}"
            ));
        }
        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages after MarkRead failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing message after MarkRead".to_string())?;
        if summary.is_unread {
            return Err("expected client summary is_unread == false after MarkRead".to_string());
        }
        let msg_id = summary.id.clone();

        env.driver
            .mutate(msg_id.clone(), MutationAction::Star)
            .await
            .map_err(|e| format!("Star mutation failed: {e}"))?;
        env.sync().await?;
        let flags = server_message_flags(&env.store, "INBOX", "<core-plain-1@conformance.test>")?;
        if !has_flag_ci(&flags, "\\Flagged") {
            return Err(format!(
                "expected server INBOX message to have \\Flagged after Star, got: {flags:?}"
            ));
        }
        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages after Star failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing message after Star".to_string())?;
        if !summary.is_starred {
            return Err("expected client summary is_starred == true after Star".to_string());
        }
        let msg_id = summary.id.clone();

        env.driver
            .mutate(msg_id.clone(), MutationAction::Unstar)
            .await
            .map_err(|e| format!("Unstar mutation failed: {e}"))?;
        env.driver
            .mutate(msg_id, MutationAction::MarkUnread)
            .await
            .map_err(|e| format!("MarkUnread mutation failed: {e}"))?;
        env.sync().await?;
        let flags = server_message_flags(&env.store, "INBOX", "<core-plain-1@conformance.test>")?;
        if has_flag_ci(&flags, "\\Seen") || has_flag_ci(&flags, "\\Flagged") {
            return Err(format!(
                "expected neither \\Seen nor \\Flagged on server after Unstar+MarkUnread, got: {flags:?}"
            ));
        }
        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages after Unstar+MarkUnread failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing message after Unstar+MarkUnread".to_string())?;
        if !summary.is_unread || summary.is_starred {
            return Err(format!(
                "expected is_unread == true && is_starred == false, got is_unread={} is_starred={}",
                summary.is_unread, summary.is_starred
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_folder_mutations_archive_and_trash(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_ATTACH.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:30:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let plain = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing <core-plain-1@conformance.test> in INBOX".to_string())?;
        let multi = find_by_msgid(&msgs, "<core-multi-1@conformance.test>")
            .ok_or_else(|| "missing <core-multi-1@conformance.test> in INBOX".to_string())?;

        env.driver
            .mutate(plain.id.clone(), MutationAction::Archive)
            .await
            .map_err(|e| format!("Archive mutation failed: {e}"))?;
        env.driver
            .mutate(multi.id.clone(), MutationAction::Trash)
            .await
            .map_err(|e| format!("Trash mutation failed: {e}"))?;
        env.sync().await?;

        let inbox_snap = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "server INBOX missing".to_string())?;
        if !inbox_snap.messages.is_empty() {
            return Err(format!(
                "expected 0 messages in server INBOX after Archive+Trash, got {}",
                inbox_snap.messages.len()
            ));
        }
        if !server_folder_contains_msgid(&env.store, "Archive", "<core-plain-1@conformance.test>")?
        {
            return Err(
                "expected server Archive to contain <core-plain-1@conformance.test>".to_string(),
            );
        }
        if !server_folder_contains_msgid(&env.store, "Trash", "<core-multi-1@conformance.test>")? {
            return Err(
                "expected server Trash to contain <core-multi-1@conformance.test>".to_string(),
            );
        }

        let client_inbox = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages after Archive+Trash failed: {e}"))?;
        if !client_inbox.is_empty() {
            return Err(format!(
                "expected 0 messages in client INBOX after Archive+Trash, got {}",
                client_inbox.len()
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_folder_move_fallback_without_move_ext(driver_cmd: &str) -> Result<(), String> {
    let profile = ImapProfile {
        enable_move: false,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        profile,
        SmtpProfile::default(),
        false,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let plain = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing <core-plain-1@conformance.test> in INBOX".to_string())?;

        env.driver
            .mutate(plain.id.clone(), MutationAction::Archive)
            .await
            .map_err(|e| format!("Archive mutation without MOVE failed: {e}"))?;
        env.sync().await?;

        let inbox_snap = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "server INBOX missing".to_string())?;
        if !inbox_snap.messages.is_empty() {
            return Err(format!(
                "expected 0 messages in server INBOX after MOVE fallback, got {}",
                inbox_snap.messages.len()
            ));
        }
        if !server_folder_contains_msgid(&env.store, "Archive", "<core-plain-1@conformance.test>")? {
            return Err(
                "expected server Archive to contain <core-plain-1@conformance.test> after MOVE fallback"
                    .to_string(),
            );
        }

        let log = env.store.command_log();
        if log.iter().any(|line| is_imap_command(line, "MOVE")) {
            return Err(format!(
                "client sent MOVE despite server not advertising MOVE capability: {log:?}"
            ));
        }
        if !log
            .iter()
            .any(|line| is_imap_command(line, "COPY") || is_imap_command(line, "APPEND"))
        {
            return Err(format!(
                "expected client to fall back to COPY or APPEND when MOVE is unadvertised, log: {log:?}"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_folder_crud_create_rename_delete(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        env.sync().await?;

        env.driver
            .create_folder("Projects/2026".to_string())
            .await
            .map_err(|e| format!("create_folder failed: {e}"))?;
        if !env
            .store
            .list_folders()
            .iter()
            .any(|f| f.name == "Projects/2026")
        {
            return Err("server missing created folder `Projects/2026`".to_string());
        }
        let client_folders = env
            .driver
            .list_folders()
            .await
            .map_err(|e| format!("list_folders after create failed: {e}"))?;
        if !client_folders.iter().any(|f| f.name == "Projects/2026") {
            return Err(format!(
                "client list_folders missing `Projects/2026`, got: {client_folders:?}"
            ));
        }

        env.driver
            .rename_folder(
                "Projects/2026".to_string(),
                "Projects/Archive2026".to_string(),
            )
            .await
            .map_err(|e| format!("rename_folder failed: {e}"))?;
        let server_folders = env.store.list_folders();
        if !server_folders
            .iter()
            .any(|f| f.name == "Projects/Archive2026")
            || server_folders.iter().any(|f| f.name == "Projects/2026")
        {
            let names: Vec<&str> = server_folders.iter().map(|f| f.name.as_str()).collect();
            return Err(format!(
                "server folder rename did not converge (`Projects/2026` -> `Projects/Archive2026`): {names:?}"
            ));
        }

        env.driver
            .delete_folder("Projects/Archive2026".to_string())
            .await
            .map_err(|e| format!("delete_folder failed: {e}"))?;
        if env
            .store
            .list_folders()
            .iter()
            .any(|f| f.name == "Projects/Archive2026")
        {
            return Err("server still contains deleted folder `Projects/Archive2026`".to_string());
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_custom_imap_keywords_roundtrip(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let plain = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing <core-plain-1@conformance.test> in INBOX".to_string())?;

        env.driver
            .set_keywords(
                plain.id.clone(),
                vec!["$Important".to_string(), "project-alpha".to_string()],
            )
            .await
            .map_err(|e| format!("set_keywords failed: {e}"))?;
        env.sync().await?;

        let server_flags =
            server_message_flags(&env.store, "INBOX", "<core-plain-1@conformance.test>")?;
        if !has_flag_ci(&server_flags, "$Important")
            || !has_flag_ci(&server_flags, "project-alpha")
        {
            return Err(format!(
                "expected server flags to contain `$Important` and `project-alpha`, got: {server_flags:?}"
            ));
        }

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages after set_keywords failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| "missing <core-plain-1@conformance.test> after sync".to_string())?;
        if !has_flag_ci(&summary.keywords, "$Important")
            || !has_flag_ci(&summary.keywords, "project-alpha")
        {
            return Err(format!(
                "expected client keywords to contain `$Important` and `project-alpha`, got: {:?}",
                summary.keywords
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

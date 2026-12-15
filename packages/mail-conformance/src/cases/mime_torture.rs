//! MIME torture, legacy charsets, transfer encodings, and parser resilience conformance cases.

use crate::cases::{contains_ascii_ci, find_by_msgid, CaseEnv};
use crate::fixtures::{
    build_deep_mime_bomb, build_uw_imap_torture, MSG_EMPTY_PLAIN_RICH_HTML, MSG_FORMAT_FLOWED,
    MSG_INVALID_UTF8_RECOVERY, MSG_LEGACY_CHARSETS_SHIFT_JIS, MSG_MISSING_CLOSING_BOUNDARY,
    MSG_MULTIPART_RELATED_CID, MSG_OBS_HEADER_COLON_SPACE, MSG_PLAIN_1, MSG_QP_EDGE,
    MSG_WINDOWS_1252_AS_LATIN1,
};
use crate::protocol::DriverCapabilities;

/// Dispatch a MIME torture profile conformance test case.
pub(crate) async fn run(
    case_id: &str,
    _caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "mime.uw_imap_six_level_torture" => Some(case_uw_imap_six_level_torture(driver_cmd).await),
        "mime.deep_nesting_bomb_bounded" => Some(case_deep_nesting_bomb_bounded(driver_cmd).await),
        "mime.quoted_printable_soft_breaks_and_malformed" => {
            Some(case_quoted_printable_soft_breaks_and_malformed(driver_cmd).await)
        }
        "mime.windows1252_labeled_as_iso8859_1" => {
            Some(case_windows1252_labeled_as_iso8859_1(driver_cmd).await)
        }
        "mime.legacy_charset_shift_jis" => Some(case_legacy_charset_shift_jis(driver_cmd).await),
        "mime.invalid_utf8_bytes_recovery" => {
            Some(case_invalid_utf8_bytes_recovery(driver_cmd).await)
        }
        "mime.multipart_related_inline_cid" => {
            Some(case_multipart_related_inline_cid(driver_cmd).await)
        }
        "mime.missing_closing_boundary_recovery" => {
            Some(case_missing_closing_boundary_recovery(driver_cmd).await)
        }
        "mime.format_flowed_delsp_unwrapping" => {
            Some(case_format_flowed_delsp_unwrapping(driver_cmd).await)
        }
        "mime.empty_plain_falls_back_to_html" => {
            Some(case_empty_plain_falls_back_to_html(driver_cmd).await)
        }
        "mime.obsolete_header_colon_whitespace" => {
            Some(case_obsolete_header_colon_whitespace(driver_cmd).await)
        }
        _ => None,
    }
}

async fn case_uw_imap_six_level_torture(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            build_uw_imap_torture(),
            &[],
            "15-Dec-2026 11:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        if msgs.len() != 1 {
            return Err(format!(
                "expected exactly 1 top-level message in INBOX (inner RFC822 parts must not leak), got {}",
                msgs.len()
            ));
        }
        let msg = find_by_msgid(&msgs, "<torture-uw-1@conformance.test>")
            .ok_or_else(|| "missing <torture-uw-1@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("TORTURE-TOP-TOKEN") {
            return Err(format!(
                "expected body_text to contain `TORTURE-TOP-TOKEN`, got: {:?}",
                detail.body_text
            ));
        }
        if !detail
            .attachments
            .iter()
            .any(|a| a.filename == "outer-summary.pdf")
        {
            return Err(format!(
                "expected outer attachment `outer-summary.pdf`, got: {:?}",
                detail.attachments
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_deep_nesting_bomb_bounded(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            build_deep_mime_bomb(250),
            &[],
            "15-Dec-2026 11:05:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:06:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let bomb = find_by_msgid(&msgs, "<torture-depth-bomb@conformance.test>")
            .ok_or_else(|| "missing <torture-depth-bomb@conformance.test> in INBOX".to_string())?;
        if find_by_msgid(&msgs, "<core-plain-1@conformance.test>").is_none() {
            return Err(
                "sibling canary message <core-plain-1@conformance.test> was dropped alongside deep MIME bomb"
                    .to_string(),
            );
        }

        let _ = env
            .driver
            .read_message(bomb.id.clone())
            .await
            .map_err(|e| format!("read_message on 250-level MIME bomb failed: {e}"))?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_quoted_printable_soft_breaks_and_malformed(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_QP_EDGE.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:10:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-qp-1@conformance.test>")
            .ok_or_else(|| "missing <torture-qp-1@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        for expected in ["foobar", "bazqux", "=ZZ", "café"] {
            if !detail.body_text.contains(expected) {
                return Err(format!(
                    "expected Quoted-Printable body to contain `{expected}`, got: {:?}",
                    detail.body_text
                ));
            }
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_windows1252_labeled_as_iso8859_1(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_WINDOWS_1252_AS_LATIN1.to_vec(),
            &[],
            "15-Dec-2026 11:15:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-win1252@conformance.test>")
            .ok_or_else(|| "missing <torture-win1252@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("€50") {
            return Err(format!(
                "expected Windows-1252 euro sign `€50`, got: {:?}",
                detail.body_text
            ));
        }
        if !detail.body_text.contains('\u{201C}') || !detail.body_text.contains('\u{201D}') {
            return Err(format!(
                "expected Windows-1252 curly quotes around `quoted`, got: {:?}",
                detail.body_text
            ));
        }
        if !detail.body_text.contains('\u{2013}') {
            return Err(format!(
                "expected Windows-1252 en-dash U+2013, got: {:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_legacy_charset_shift_jis(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_LEGACY_CHARSETS_SHIFT_JIS.to_vec(),
            &[],
            "15-Dec-2026 11:20:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-sjis@conformance.test>")
            .ok_or_else(|| "missing <torture-sjis@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("東京テスト") {
            return Err(format!(
                "expected transcoded Shift_JIS text `東京テスト`, got: {:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_invalid_utf8_bytes_recovery(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_INVALID_UTF8_RECOVERY.to_vec(),
            &[],
            "15-Dec-2026 11:25:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-bad-utf8@conformance.test>")
            .ok_or_else(|| "missing <torture-bad-utf8@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("BEFORE_BAD_BYTES")
            || !detail.body_text.contains("AFTER_BAD_BYTES")
        {
            return Err(format!(
                "expected both `BEFORE_BAD_BYTES` and `AFTER_BAD_BYTES` after invalid UTF-8 recovery, got: {:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_multipart_related_inline_cid(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_MULTIPART_RELATED_CID.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:30:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-cid-1@conformance.test>")
            .ok_or_else(|| "missing <torture-cid-1@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("Plain text fallback")
            && !detail.body_text.contains("Inline logo")
        {
            return Err(format!(
                "expected readable body text (`Plain text fallback` or `Inline logo`), got: {:?}",
                detail.body_text
            ));
        }
        if detail
            .attachments
            .iter()
            .any(|a| a.filename.eq_ignore_ascii_case("logo.png"))
        {
            return Err(format!(
                "inline CID image `logo.png` leaked into regular attachments: {:?}",
                detail.attachments
            ));
        }
        let cid_handled = detail
            .inline_cids
            .iter()
            .any(|c| c.contains("logo1@conformance.test"))
            || detail
                .body_html
                .as_deref()
                .unwrap_or("")
                .contains("logo1@conformance.test")
            || detail.body_text.contains("Plain text fallback");
        if !cid_handled {
            return Err(
                "multipart/related inline CID part was neither tracked nor safely resolved"
                    .to_string(),
            );
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_missing_closing_boundary_recovery(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_MISSING_CLOSING_BOUNDARY.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:35:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-no-close@conformance.test>")
            .ok_or_else(|| "missing <torture-no-close@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("RECOVERED_TRUNCATED_PART") {
            return Err(format!(
                "expected body_text to contain `RECOVERED_TRUNCATED_PART`, got: {:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_format_flowed_delsp_unwrapping(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_FORMAT_FLOWED.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:40:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-flowed@conformance.test>")
            .ok_or_else(|| "missing <torture-flowed@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        let expected_paragraph = "This paragraph is soft-wrapped across multiple lines using RFC 3676 flowed formatting.";
        if !detail.body_text.contains(expected_paragraph) {
            return Err(format!(
                "RFC 3676 flowed paragraph was not unwrapped cleanly, got: {:?}",
                detail.body_text
            ));
        }
        let lines: Vec<&str> = detail.body_text.lines().collect();
        let dash_pos = lines.iter().position(|line| line.trim_end() == "--");
        let sig_preserved = dash_pos.is_some_and(|idx| {
            lines
                .iter()
                .skip(idx + 1)
                .any(|line| line.trim() == "Flowed Signature")
        });
        if !sig_preserved {
            return Err(format!(
                "expected `Flowed Signature` on its own line after `--` separator, got: {:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_empty_plain_falls_back_to_html(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_EMPTY_PLAIN_RICH_HTML.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:45:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-empty-plain@conformance.test>")
            .ok_or_else(|| "missing <torture-empty-plain@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("VISIBLE_HTML_FALLBACK") {
            return Err(format!(
                "expected HTML fallback text `VISIBLE_HTML_FALLBACK` for empty text/plain part, got: {:?}",
                detail.body_text
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_obsolete_header_colon_whitespace(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.store.deliver(
            "INBOX",
            MSG_OBS_HEADER_COLON_SPACE.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 11:50:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<torture-obs-colon@conformance.test>")
            .ok_or_else(|| "missing <torture-obs-colon@conformance.test> in INBOX".to_string())?;
        let detail = env
            .driver
            .read_message(msg.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.subject.contains("Obsolete colon spacing") {
            return Err(format!(
                "expected Subject `Obsolete colon spacing`, got: {:?}",
                detail.subject
            ));
        }
        if !contains_ascii_ci(&detail.from, "obscolon@example.org") {
            return Err(format!(
                "expected From containing `obscolon@example.org`, got: {:?}",
                detail.from
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

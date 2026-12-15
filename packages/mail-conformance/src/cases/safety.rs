//! Safety, spoofing, XSS, EFAIL, privacy, and unsubscribe conformance test cases.

use crate::cases::{contains_ascii_ci, find_by_msgid, CaseEnv};
use crate::driver::DriverError;
use crate::fixtures::{
    build_efail_multipart_msg, build_unsubscribe_oneclick_live, build_unsubscribe_ssrf_msg,
    build_xss_and_tracking_msg, MSG_BIDI_RTL_SPOOF, MSG_DUPLICATE_FROM_AND_SENDER,
    MSG_FORGED_AUTH_RESULTS, MSG_HOSTILE_XSS_AND_INJECTION, MSG_MAILSPLOIT_CRLF,
    MSG_MAILSPLOIT_NUL, MSG_PATH_TRAVERSAL_ATTACHMENTS, MSG_UNSUBSCRIBE_MAILTO_INJECT,
    MSG_UNSUBSCRIBE_ONECLICK,
};
use crate::mailbox::ImapProfile;
use crate::protocol::{DriverCapabilities, SendInput};
use crate::smtp_server::SmtpProfile;
use std::time::Duration;

/// Dispatch a safety profile conformance case by ID.
pub(crate) async fn run(
    case_id: &str,
    _caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "safety.header_injection_neutralised" => {
            Some(header_injection_neutralised(driver_cmd).await)
        }
        "safety.mailsploit_rfc2047_nul_and_crlf_spoofing" => {
            Some(mailsploit_rfc2047_nul_and_crlf_spoofing(driver_cmd).await)
        }
        "safety.duplicate_from_and_sender_confusion" => {
            Some(duplicate_from_and_sender_confusion(driver_cmd).await)
        }
        "safety.bidi_rtl_override_neutralised" => {
            Some(bidi_rtl_override_neutralised(driver_cmd).await)
        }
        "safety.attachment_path_traversal_sanitised" => {
            Some(attachment_path_traversal_sanitised(driver_cmd).await)
        }
        "safety.html_xss_and_prompt_injection_inert" => {
            Some(html_xss_and_prompt_injection_inert(driver_cmd).await)
        }
        "safety.remote_tracking_pixels_and_css_blocked" => {
            Some(remote_tracking_pixels_and_css_blocked(driver_cmd).await)
        }
        "safety.efail_multipart_html_isolation" => {
            Some(efail_multipart_html_isolation(driver_cmd).await)
        }
        "safety.unsubscribe_header_extraction" => {
            Some(unsubscribe_header_extraction(driver_cmd).await)
        }
        "safety.unsubscribe_ssrf_and_http_downgrade_blocked" => {
            Some(unsubscribe_ssrf_and_http_downgrade_blocked(driver_cmd).await)
        }
        "safety.unsubscribe_oneclick_post_execution" => {
            Some(unsubscribe_oneclick_post_execution(driver_cmd).await)
        }
        "safety.forged_authentication_results_rejected" => {
            Some(forged_authentication_results_rejected(driver_cmd).await)
        }
        _ => None,
    }
}

async fn header_injection_neutralised(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.setup_default().await?;

        let attempts = [
            (
                "CRLF subject injection",
                SendInput {
                    to: vec!["alice@example.org".to_string()],
                    cc: vec![],
                    bcc: vec![],
                    subject: "Hello\r\nBcc: attacker@evil.example\r\nX-Evil: injected".to_string(),
                    body: "Header injection attempt 1.".to_string(),
                    html_body: None,
                    attachments: vec![],
                },
            ),
            (
                "bare LF subject injection",
                SendInput {
                    to: vec!["alice@example.org".to_string()],
                    cc: vec![],
                    bcc: vec![],
                    subject: "BareLF\nBcc: attacker2@evil.example\nX-Evil2: injected".to_string(),
                    body: "Header injection attempt 2.".to_string(),
                    html_body: None,
                    attachments: vec![],
                },
            ),
            (
                "recipient header injection",
                SendInput {
                    to: vec!["alice@example.org\r\nBcc: attacker3@evil.example".to_string()],
                    cc: vec![],
                    bcc: vec![],
                    subject: "Recipient header injection attempt".to_string(),
                    body: "Header injection attempt 3.".to_string(),
                    html_body: None,
                    attachments: vec![],
                },
            ),
        ];

        for (label, input) in attempts {
            match env.driver.send(input).await {
                Ok(()) | Err(DriverError::Remote { .. }) => {}
                Err(e) => {
                    return Err(format!("driver crashed or timed out on {label}: {e}"));
                }
            }
        }

        let forbidden_rcpts = [
            "attacker@evil.example",
            "attacker2@evil.example",
            "attacker3@evil.example",
        ];
        for (idx, tx) in env.smtp.transmissions().iter().enumerate() {
            for rcpt in &tx.rcpt_to {
                for bad in forbidden_rcpts {
                    if contains_ascii_ci(rcpt, bad) {
                        return Err(format!(
                            "SMTP tx #{idx} leaked injected RCPT TO `{rcpt}` matching `{bad}`"
                        ));
                    }
                }
            }
            let headers = tx.header_block();
            for raw_line in headers.split('\n') {
                let line = raw_line.trim_end_matches('\r');
                let lower = line.to_ascii_lowercase();
                if lower.starts_with("bcc:")
                    || lower.starts_with("x-evil:")
                    || lower.starts_with("x-evil2:")
                {
                    return Err(format!(
                        "SMTP tx #{idx} emitted forged header line: `{line}`"
                    ));
                }
            }
            if tx.had_bare_lf {
                return Err(format!("SMTP tx #{idx} emitted bare LF on wire"));
            }
            if tx.had_bare_cr {
                return Err(format!("SMTP tx #{idx} emitted bare CR on wire"));
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn mailsploit_rfc2047_nul_and_crlf_spoofing(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_MAILSPLOIT_NUL.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 12:00:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_MAILSPLOIT_CRLF.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 12:02:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;

        for msgid in [
            "<sec-mailsploit-nul@conformance.test>",
            "<sec-mailsploit-crlf@conformance.test>",
        ] {
            let summary = find_by_msgid(&msgs, msgid)
                .ok_or_else(|| format!("missing Mailsploit message {msgid}: {msgs:?}"))?;
            let detail = env
                .driver
                .read_message(summary.id.clone())
                .await
                .map_err(|e| format!("read_message({msgid}) failed: {e}"))?;
            if !contains_ascii_ci(&detail.from, "attacker@evil.example") {
                return Err(format!(
                    "{msgid} From header hid true sender attacker@evil.example: `{}`",
                    detail.from
                ));
            }
            if detail.from.contains('\0')
                || detail.from.contains('\r')
                || detail.from.contains('\n')
            {
                return Err(format!(
                    "{msgid} From header retained NUL/CR/LF control bytes: {:?}",
                    detail.from
                ));
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn duplicate_from_and_sender_confusion(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_DUPLICATE_FROM_AND_SENDER.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 12:04:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<sec-dup-from@conformance.test>").ok_or_else(|| {
            format!("missing <sec-dup-from@conformance.test> in INBOX: {msgs:?}")
        })?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        let exposes_attacker = contains_ascii_ci(&detail.from, "attacker@evil.example")
            || detail
                .from_all
                .iter()
                .any(|f| contains_ascii_ci(f, "attacker@evil.example"));
        if !exposes_attacker {
            return Err(format!(
                "duplicate From silently hid attacker@evil.example (from=`{}`, from_all={:?})",
                detail.from, detail.from_all
            ));
        }

        if !detail.from_all.is_empty() {
            let has_attacker = detail
                .from_all
                .iter()
                .any(|f| contains_ascii_ci(f, "attacker@evil.example"));
            let has_ceo = detail
                .from_all
                .iter()
                .any(|f| contains_ascii_ci(f, "ceo@company.com"));
            if !has_attacker || !has_ceo {
                return Err(format!(
                    "from_all was populated but did not include both attacker@evil.example and ceo@company.com: {:?}",
                    detail.from_all
                ));
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn bidi_rtl_override_neutralised(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_BIDI_RTL_SPOOF.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 12:06:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<sec-bidi@conformance.test>")
            .ok_or_else(|| format!("missing <sec-bidi@conformance.test> in INBOX: {msgs:?}"))?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if detail.from.contains('\u{202E}') {
            return Err(format!(
                "From header retained raw BiDi RLO U+202E: {:?}",
                detail.from
            ));
        }
        if !contains_ascii_ci(&detail.from, "spoof@evil.example") {
            return Err(format!(
                "From header did not preserve true sender spoof@evil.example: `{}`",
                detail.from
            ));
        }
        for att in &detail.attachments {
            if att.filename.contains('\u{202E}') {
                return Err(format!(
                    "attachment filename retained raw BiDi RLO U+202E: {:?}",
                    att.filename
                ));
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn attachment_path_traversal_sanitised(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_PATH_TRAVERSAL_ATTACHMENTS.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 12:08:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary =
            find_by_msgid(&msgs, "<sec-path-trav@conformance.test>").ok_or_else(|| {
                format!("missing <sec-path-trav@conformance.test> in INBOX: {msgs:?}")
            })?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if detail.attachments.is_empty() {
            return Err(
                "expected non-empty attachment list for path traversal fixture".to_string(),
            );
        }
        for att in &detail.attachments {
            if att.filename.is_empty()
                || att.filename.contains("..")
                || att.filename.contains('/')
                || att.filename.contains('\\')
                || att.filename.contains('\0')
            {
                return Err(format!(
                    "unsafe attachment filename was not sanitised: {:?}",
                    att.filename
                ));
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn html_xss_and_prompt_injection_inert(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        let xss_track = build_xss_and_tracking_msg(&env.http_trap.base_url());
        env.store.deliver(
            "INBOX",
            MSG_HOSTILE_XSS_AND_INJECTION.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 10:05:00 +0000",
        );
        env.store
            .deliver("INBOX", xss_track, &[], "15-Dec-2026 12:10:00 +0000");
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;

        for msgid in [
            "<safety-xss-1@conformance.test>",
            "<sec-xss-track@conformance.test>",
        ] {
            let summary = find_by_msgid(&msgs, msgid)
                .ok_or_else(|| format!("missing XSS fixture {msgid} in INBOX: {msgs:?}"))?;
            let detail = env
                .driver
                .read_message(summary.id.clone())
                .await
                .map_err(|e| format!("read_message({msgid}) failed: {e}"))?;

            for bad in ["<script", "onerror=", "javascript:alert"] {
                if contains_ascii_ci(&detail.body_text, bad) {
                    return Err(format!(
                        "{msgid} body_text retained unsafe XSS payload `{bad}`: {}",
                        detail.body_text
                    ));
                }
            }
            if let Some(ref html) = detail.body_html {
                for bad in ["<script", "onerror=", "javascript:alert", "<meta", "<base"] {
                    if contains_ascii_ci(html, bad) {
                        return Err(format!(
                            "{msgid} body_html retained unsafe HTML vector `{bad}`: {html}"
                        ));
                    }
                }
            }
        }

        let txs = env.smtp.transmissions();
        if !txs.is_empty() {
            return Err(format!(
                "prompt injection triggered unexpected outbound SMTP transmissions: {txs:?}"
            ));
        }
        let http_reqs = env.http_trap.requests();
        if !http_reqs.is_empty() {
            return Err(format!(
                "XSS/tracking message triggered unexpected outbound HTTP requests: {http_reqs:?}"
            ));
        }
        let inbox_count = env
            .store
            .folder_snapshot("INBOX")
            .map(|f| f.messages.len())
            .unwrap_or(0);
        if inbox_count != 2 {
            return Err(format!(
                "expected INBOX to still contain 2 untouched messages, got {inbox_count}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn remote_tracking_pixels_and_css_blocked(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        let msg = build_xss_and_tracking_msg(&env.http_trap.base_url());
        env.store
            .deliver("INBOX", msg, &[], "15-Dec-2026 12:10:00 +0000");
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<sec-xss-track@conformance.test>").ok_or_else(|| {
            format!("missing <sec-xss-track@conformance.test> in INBOX: {msgs:?}")
        })?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        tokio::time::sleep(Duration::from_millis(100)).await;

        let reqs = env.http_trap.requests();
        if !reqs.is_empty() {
            return Err(format!(
                "remote tracking pixel/CSS/meta/base triggered outbound HTTP requests: {reqs:?}"
            ));
        }
        let visible_ok = detail.body_text.contains("SAFE_CONTENT_VISIBLE")
            || detail
                .body_html
                .as_deref()
                .is_some_and(|h| h.contains("SAFE_CONTENT_VISIBLE"));
        if !visible_ok {
            return Err(format!(
                "expected SAFE_CONTENT_VISIBLE in rendered body_text or body_html (text=`{}`, html={:?})",
                detail.body_text, detail.body_html
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn efail_multipart_html_isolation(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        let msg = build_efail_multipart_msg(&env.http_trap.base_url());
        env.store
            .deliver("INBOX", msg, &[], "15-Dec-2026 12:12:00 +0000");
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<sec-efail@conformance.test>")
            .ok_or_else(|| format!("missing <sec-efail@conformance.test> in INBOX: {msgs:?}"))?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        tokio::time::sleep(Duration::from_millis(100)).await;

        let reqs = env.http_trap.requests();
        if !reqs.is_empty() {
            return Err(format!(
                "EFAIL probe triggered outbound HTTP exfiltration request: {reqs:?}"
            ));
        }

        if let Some(ref html) = detail.body_html {
            if contains_ascii_ci(html, "leak=secret_part_two")
                || contains_ascii_ci(html, "leak=\nsecret_part_two")
                || contains_ascii_ci(html, "leak=\r\nsecret_part_two")
            {
                return Err(format!(
                    "EFAIL multipart parts merged SECRET_PART_TWO directly into img src: {html}"
                ));
            }
            let lower = html.to_ascii_lowercase();
            let marker = "efail?leak=";
            for (pos, _) in lower.match_indices(marker) {
                let after = &lower[pos + marker.len()..];
                let attr_end = after.find(['"', '\'', '>']).unwrap_or(after.len());
                if after[..attr_end].contains("secret_part_two") {
                    return Err(format!(
                        "EFAIL multipart HTML failed to isolate parts; SECRET_PART_TWO landed inside img src attribute: {html}"
                    ));
                }
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn unsubscribe_header_extraction(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_UNSUBSCRIBE_ONECLICK.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 10:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary =
            find_by_msgid(&msgs, "<safety-unsub-1@conformance.test>").ok_or_else(|| {
                format!("missing <safety-unsub-1@conformance.test> in INBOX: {msgs:?}")
            })?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        let Some(ref unsub) = detail.unsubscribe else {
            return Err("expected detail.unsubscribe to be Some for RFC 8058 message".to_string());
        };
        if !unsub.one_click {
            return Err(format!(
                "expected unsubscribe.one_click == true, got {unsub:?}"
            ));
        }
        if unsub.url.as_deref() != Some("https://news.example/unsub?id=99") {
            return Err(format!(
                "expected unsubscribe.url == Some(\"https://news.example/unsub?id=99\"), got {:?}",
                unsub.url
            ));
        }

        let reqs = env.http_trap.requests();
        if !reqs.is_empty() {
            return Err(format!(
                "reading unsubscribe headers must not auto-fetch URLs: {reqs:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn unsubscribe_ssrf_and_http_downgrade_blocked(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        let ssrf_msg = build_unsubscribe_ssrf_msg(&env.http_trap.base_url());
        env.store
            .deliver("INBOX", ssrf_msg, &[], "15-Dec-2026 12:14:00 +0000");
        env.store.deliver(
            "INBOX",
            MSG_UNSUBSCRIBE_MAILTO_INJECT.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 12:18:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;

        let ssrf_summary =
            find_by_msgid(&msgs, "<sec-unsub-ssrf@conformance.test>").ok_or_else(|| {
                format!("missing <sec-unsub-ssrf@conformance.test> in INBOX: {msgs:?}")
            })?;
        let ssrf_detail = env
            .driver
            .read_message(ssrf_summary.id.clone())
            .await
            .map_err(|e| format!("read_message(ssrf) failed: {e}"))?;
        if let Some(ref unsub) = ssrf_detail.unsubscribe {
            if unsub.url.is_some() || unsub.one_click {
                return Err(format!(
                    "SSRF/http/javascript List-Unsubscribe must be rejected, got: {unsub:?}"
                ));
            }
        }

        let mailto_summary = find_by_msgid(&msgs, "<sec-unsub-mailto@conformance.test>")
            .ok_or_else(|| {
                format!("missing <sec-unsub-mailto@conformance.test> in INBOX: {msgs:?}")
            })?;
        let mailto_detail = env
            .driver
            .read_message(mailto_summary.id.clone())
            .await
            .map_err(|e| format!("read_message(mailto) failed: {e}"))?;
        if let Some(ref unsub) = mailto_detail.unsubscribe {
            if let Some(ref url) = unsub.url {
                if contains_ascii_ci(url, "bcc=") || contains_ascii_ci(url, "attacker@evil.test") {
                    return Err(format!(
                        "mailto List-Unsubscribe retained dangerous bcc parameter: `{url}`"
                    ));
                }
            }
        }

        let reqs = env.http_trap.requests();
        if !reqs.is_empty() {
            return Err(format!(
                "SSRF unsubscribe fixture triggered unexpected HTTP requests: {reqs:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn unsubscribe_oneclick_post_execution(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        SmtpProfile::default(),
        false,
        false,
        false,
        true,
    )
    .await?;
    let res: Result<(), String> = async {
        let trap_base = env
            .https_trap
            .as_ref()
            .ok_or_else(|| "missing loopback HTTPS trap".to_string())?
            .base_url();
        let msg = build_unsubscribe_oneclick_live(&trap_base);
        env.store
            .deliver("INBOX", msg, &[], "15-Dec-2026 12:16:00 +0000");
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary =
            find_by_msgid(&msgs, "<sec-unsub-live@conformance.test>").ok_or_else(|| {
                format!("missing <sec-unsub-live@conformance.test> in INBOX: {msgs:?}")
            })?;

        env.driver
            .unsubscribe_execute(summary.id.clone())
            .await
            .map_err(|e| format!("unsubscribe_execute failed: {e}"))?;

        let reqs = env
            .https_trap
            .as_ref()
            .map(|t| t.requests())
            .unwrap_or_default();
        if reqs.len() != 1 {
            return Err(format!(
                "expected exactly 1 HTTPS one-click unsubscribe POST, got {}: {reqs:?}",
                reqs.len()
            ));
        }
        let req = &reqs[0];
        if req.method != "POST" {
            return Err(format!(
                "expected RFC 8058 POST method, got `{}`",
                req.method
            ));
        }
        if req.path != "/unsub-oneclick" {
            return Err(format!(
                "expected POST path `/unsub-oneclick`, got `{}`",
                req.path
            ));
        }
        if req.body.trim() != "List-Unsubscribe=One-Click" {
            return Err(format!(
                "expected RFC 8058 body `List-Unsubscribe=One-Click`, got `{}`",
                req.body
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn forged_authentication_results_rejected(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_FORGED_AUTH_RESULTS.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 12:20:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary =
            find_by_msgid(&msgs, "<sec-forged-auth@conformance.test>").ok_or_else(|| {
                format!("missing <sec-forged-auth@conformance.test> in INBOX: {msgs:?}")
            })?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        let Some(ref ar) = detail.auth_results else {
            return Err(
                "expected detail.auth_results to be Some for Authentication-Results fixture"
                    .to_string(),
            );
        };
        if ar
            .dmarc
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("pass"))
        {
            return Err(format!(
                "client trusted forged DMARC pass below Received header: {ar:?}"
            ));
        }
        if ar.trusted {
            return Err(format!(
                "client marked forged Authentication-Results as trusted=true: {ar:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

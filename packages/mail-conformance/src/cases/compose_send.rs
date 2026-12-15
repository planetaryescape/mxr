//! Compose, reply, reply-all, forward, draft lifecycle, SMTP wire safety, and mboxrd export cases.

use super::{contains_ascii_ci, encode_base64_std, find_by_msgid, CaseEnv};
use crate::fixtures::core::{make_simple_eml, MSG_RFC2231_CONTINUATION, RFC2231_BINARY_PAYLOAD};
use crate::mailbox::{extract_all_headers, extract_header, ImapProfile};
use crate::protocol::{
    DraftInput, DriverCapabilities, ForwardInput, OutboundAttachment, ReplyInput, SendInput,
};
use crate::smtp_server::{CapturedTransmission, SmtpProfile};

/// Execute one compose, draft, SMTP, or mboxrd export conformance case if `case_id` belongs to this module.
pub(crate) async fn run(
    case_id: &str,
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "compose.send_basic_and_wire_headers" => {
            Some(case_send_basic_and_wire_headers(driver_cmd).await)
        }
        "compose.bcc_strip_wire_safety" => Some(case_bcc_strip_wire_safety(driver_cmd).await),
        "compose.reply_threading_headers" => Some(case_reply_threading_headers(driver_cmd).await),
        "compose.reply_to_precedence_over_from" => {
            Some(case_reply_to_precedence_over_from(driver_cmd).await)
        }
        "compose.reply_all_self_alias_dedup" => {
            Some(case_reply_all_self_alias_dedup(driver_cmd).await)
        }
        "compose.forward_preserves_binary_attachments" => {
            Some(case_forward_preserves_binary_attachments(driver_cmd).await)
        }
        "compose.send_binary_and_zero_byte_attachments" => {
            Some(case_send_binary_and_zero_byte_attachments(driver_cmd).await)
        }
        "compose.draft_save_and_sync" => Some(case_draft_save_and_sync(caps, driver_cmd).await),
        "compose.draft_update_and_delete_no_duplicates" => {
            Some(case_draft_update_and_delete_no_duplicates(driver_cmd).await)
        }
        "compose.line_length_998_folding" => Some(case_line_length_998_folding(driver_cmd).await),
        "compose.smtp_dot_stuffing_and_strict_crlf" => {
            Some(case_smtp_dot_stuffing_and_strict_crlf(driver_cmd).await)
        }
        "compose.smtp_4xx_defer_vs_5xx_permanent" => {
            Some(case_smtp_4xx_defer_vs_5xx_permanent(driver_cmd).await)
        }
        "compose.smtp_partial_rcpt_rejection" => {
            Some(case_smtp_partial_rcpt_rejection(driver_cmd).await)
        }
        "compose.mboxrd_export_from_escaping" => {
            Some(case_mboxrd_export_from_escaping(driver_cmd).await)
        }
        _ => None,
    }
}

fn rcpt_contains(rcpt_to: &[String], email: &str) -> bool {
    rcpt_to.iter().any(|r| contains_ascii_ci(r, email))
}

fn strip_whitespace(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn require_single_tx(
    txs: &[CapturedTransmission],
    context: &str,
) -> Result<CapturedTransmission, String> {
    if txs.len() != 1 {
        return Err(format!(
            "{context}: expected 1 SMTP transmission, captured {}",
            txs.len()
        ));
    }
    Ok(txs[0].clone())
}

fn require_nonempty_header(raw: &[u8], name: &str) -> Result<String, String> {
    let val = extract_header(raw, name)
        .ok_or_else(|| format!("missing required `{name}:` header in SMTP DATA"))?;
    if val.trim().is_empty() {
        return Err(format!("empty `{name}:` header in SMTP DATA"));
    }
    Ok(val)
}

fn raw_contains_text_or_b64(raw: &[u8], needle: &str) -> bool {
    let text = String::from_utf8_lossy(raw);
    if text.contains(needle) {
        return true;
    }
    let b64 = encode_base64_std(needle.as_bytes());
    strip_whitespace(&text).contains(&b64)
}

async fn case_send_basic_and_wire_headers(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        env.driver
            .send(SendInput {
                to: vec!["bob@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Launch checklist".to_string(),
                body: "Ready for launch.".to_string(),
                html_body: None,
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("send failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "basic send")?;
        if !contains_ascii_ci(&tx.mail_from, "user@conformance.test") {
            return Err(format!(
                "expected MAIL FROM to contain `user@conformance.test`, got `{}`",
                tx.mail_from
            ));
        }
        if !rcpt_contains(&tx.rcpt_to, "bob@example.org") {
            return Err(format!(
                "expected RCPT TO to contain `bob@example.org`, got {:?}",
                tx.rcpt_to
            ));
        }
        let _from = require_nonempty_header(&tx.raw_data, "From")?;
        let _to = require_nonempty_header(&tx.raw_data, "To")?;
        let _date = require_nonempty_header(&tx.raw_data, "Date")?;
        let _msgid = require_nonempty_header(&tx.raw_data, "Message-ID")?;
        let subject = require_nonempty_header(&tx.raw_data, "Subject")?;
        if !subject.contains("Launch checklist") {
            return Err(format!(
                "expected Subject header to contain `Launch checklist`, got `{subject}`"
            ));
        }
        if tx.had_bare_lf || tx.had_bare_cr {
            return Err(format!(
                "SMTP wire DATA violated strict CRLF: had_bare_lf={}, had_bare_cr={}",
                tx.had_bare_lf, tx.had_bare_cr
            ));
        }
        if !tx.raw_text().contains("Ready for launch.") {
            return Err("SMTP DATA body missing `Ready for launch.`".to_string());
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_bcc_strip_wire_safety(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        env.driver
            .send(SendInput {
                to: vec!["alice@example.org".to_string()],
                cc: vec!["carol@example.org".to_string()],
                bcc: vec!["secret-audit@example.org".to_string()],
                subject: "Board memo".to_string(),
                body: "Confidential review notes.".to_string(),
                html_body: None,
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("send with Bcc failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "bcc strip")?;
        for addr in [
            "alice@example.org",
            "carol@example.org",
            "secret-audit@example.org",
        ] {
            if !rcpt_contains(&tx.rcpt_to, addr) {
                return Err(format!(
                    "expected RCPT TO to include `{addr}`, got {:?}",
                    tx.rcpt_to
                ));
            }
        }
        let headers = tx.header_block();
        if !contains_ascii_ci(&headers, "alice@example.org")
            || !contains_ascii_ci(&headers, "carol@example.org")
        {
            return Err(format!(
                "SMTP headers missing visible To/Cc recipients:\n{headers}"
            ));
        }
        if contains_ascii_ci(&headers, "secret-audit@example.org") {
            return Err("BCC recipient leaked into SMTP DATA headers".to_string());
        }
        if !extract_all_headers(&tx.raw_data, "Bcc").is_empty() {
            return Err("SMTP DATA must not contain a `Bcc:` header line".to_string());
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_reply_threading_headers(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        let root_eml = make_simple_eml(
            "Alice <alice@example.org>",
            "Deployment plan",
            "<orig-root@conformance.test>",
            "Tue, 15 Dec 2026 09:00:00 +0000",
            "",
            "Initial deployment plan.",
        );
        let child_eml = make_simple_eml(
            "Alice <alice@example.org>",
            "Deployment plan",
            "<orig-child@conformance.test>",
            "Tue, 15 Dec 2026 09:10:00 +0000",
            "In-Reply-To: <orig-root@conformance.test>\r\nReferences: <orig-root@conformance.test>\r\n",
            "Updated rollout steps.",
        );
        env.store
            .deliver("INBOX", root_eml, &[], "15-Dec-2026 09:00:00 +0000");
        env.store
            .deliver("INBOX", child_eml, &[], "15-Dec-2026 09:10:00 +0000");
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let child = find_by_msgid(&msgs, "<orig-child@conformance.test>")
            .ok_or_else(|| "missing `<orig-child@conformance.test>` in INBOX".to_string())?;

        env.driver
            .reply(ReplyInput {
                message_id: child.id.clone(),
                body: "Looks good to ship.".to_string(),
            })
            .await
            .map_err(|e| format!("reply failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "reply threading")?;
        if !rcpt_contains(&tx.rcpt_to, "alice@example.org") {
            return Err(format!(
                "expected reply RCPT TO `alice@example.org`, got {:?}",
                tx.rcpt_to
            ));
        }
        let subject = require_nonempty_header(&tx.raw_data, "Subject")?;
        if !contains_ascii_ci(&subject, "re:") || !contains_ascii_ci(&subject, "Deployment plan") {
            return Err(format!(
                "expected reply Subject with `Re:` and `Deployment plan`, got `{subject}`"
            ));
        }
        let in_reply_to = require_nonempty_header(&tx.raw_data, "In-Reply-To")?;
        if !contains_ascii_ci(&in_reply_to, "<orig-child@conformance.test>") {
            return Err(format!(
                "expected In-Reply-To `<orig-child@conformance.test>`, got `{in_reply_to}`"
            ));
        }
        let references = require_nonempty_header(&tx.raw_data, "References")?;
        if !contains_ascii_ci(&references, "<orig-root@conformance.test>")
            || !contains_ascii_ci(&references, "<orig-child@conformance.test>")
        {
            return Err(format!(
                "expected References to include both root and child IDs, got `{references}`"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_reply_to_precedence_over_from(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        let eml = make_simple_eml(
            "No Reply <noreply@example.org>",
            "Support ticket update",
            "<reply-to-1@conformance.test>",
            "Tue, 15 Dec 2026 09:15:00 +0000",
            "Reply-To: Support Team <support@example.org>\r\n",
            "Please reply to support with diagnostics.",
        );
        env.store
            .deliver("INBOX", eml, &[], "15-Dec-2026 09:15:00 +0000");
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<reply-to-1@conformance.test>")
            .ok_or_else(|| "missing `<reply-to-1@conformance.test>` in INBOX".to_string())?;

        env.driver
            .reply(ReplyInput {
                message_id: msg.id.clone(),
                body: "Attached diagnostics.".to_string(),
            })
            .await
            .map_err(|e| format!("reply failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "reply-to precedence")?;
        if !rcpt_contains(&tx.rcpt_to, "support@example.org") {
            return Err(format!(
                "expected Reply-To address `support@example.org` in RCPT TO, got {:?}",
                tx.rcpt_to
            ));
        }
        if rcpt_contains(&tx.rcpt_to, "noreply@example.org") {
            return Err(format!(
                "reply must not target `noreply@example.org` when Reply-To is present: {:?}",
                tx.rcpt_to
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_reply_all_self_alias_dedup(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        let raw = concat!(
            "From: Alice <alice@example.org>\r\n",
            "To: Conformance User <user@conformance.test>, Bob <bob@example.org>\r\n",
            "Cc: Alias Self <user+alias@conformance.test>, Carol <carol@example.org>\r\n",
            "Subject: Project kickoff\r\n",
            "Date: Tue, 15 Dec 2026 09:20:00 +0000\r\n",
            "Message-ID: <reply-all-1@conformance.test>\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: text/plain; charset=utf-8\r\n",
            "\r\n",
            "Please reply all with your status.\r\n",
        );
        env.store.deliver(
            "INBOX",
            raw.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:20:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let msg = find_by_msgid(&msgs, "<reply-all-1@conformance.test>")
            .ok_or_else(|| "missing `<reply-all-1@conformance.test>` in INBOX".to_string())?;

        env.driver
            .reply_all(ReplyInput {
                message_id: msg.id.clone(),
                body: "Status looks good from my side.".to_string(),
            })
            .await
            .map_err(|e| format!("reply_all failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "reply-all self dedup")?;
        for expected in ["alice@example.org", "bob@example.org", "carol@example.org"] {
            if !rcpt_contains(&tx.rcpt_to, expected) {
                return Err(format!(
                    "expected `{expected}` in reply-all RCPT TO, got {:?}",
                    tx.rcpt_to
                ));
            }
        }
        for forbidden in ["user@conformance.test", "user+alias@conformance.test"] {
            if rcpt_contains(&tx.rcpt_to, forbidden) {
                return Err(format!(
                    "reply-all must exclude self/alias `{forbidden}`, got {:?}",
                    tx.rcpt_to
                ));
            }
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_forward_preserves_binary_attachments(driver_cmd: &str) -> Result<(), String> {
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
            .ok_or_else(|| "missing `<core-2231-cont@conformance.test>` in INBOX".to_string())?;

        env.driver
            .forward(ForwardInput {
                message_id: msg.id.clone(),
                to: vec!["dave@example.org".to_string()],
                body: "FYI forwarding report.".to_string(),
            })
            .await
            .map_err(|e| format!("forward failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "forward binary attachment")?;
        if !rcpt_contains(&tx.rcpt_to, "dave@example.org") {
            return Err(format!(
                "expected forward RCPT TO `dave@example.org`, got {:?}",
                tx.rcpt_to
            ));
        }
        let subject = require_nonempty_header(&tx.raw_data, "Subject")?;
        if !contains_ascii_ci(&subject, "fwd:")
            && !contains_ascii_ci(&subject, "Quarterly Japanese PDF report")
        {
            return Err(format!(
                "expected forward Subject with `Fwd:` or original subject, got `{subject}`"
            ));
        }
        let expected_b64 = encode_base64_std(RFC2231_BINARY_PAYLOAD);
        let stripped = strip_whitespace(&tx.raw_text());
        if !stripped.contains(&expected_b64) {
            return Err(format!(
                "forwarded MIME payload missing exact Base64 binary attachment `{expected_b64}`"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_send_binary_and_zero_byte_attachments(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        let bin_bytes: &[u8] = &[0x00, 0x01, 0x02, 0x7f, 0x80, 0xfe, 0xff, b'O', b'K'];
        let bin_b64 = encode_base64_std(bin_bytes);
        let empty_b64 = encode_base64_std(b"");

        env.driver
            .send(SendInput {
                to: vec!["bob@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Binary and empty attachments".to_string(),
                body: "Please verify both attachments.".to_string(),
                html_body: None,
                attachments: vec![
                    OutboundAttachment {
                        filename: "bin.dat".to_string(),
                        content_type: "application/octet-stream".to_string(),
                        data_base64: bin_b64.clone(),
                    },
                    OutboundAttachment {
                        filename: "empty.txt".to_string(),
                        content_type: "text/plain".to_string(),
                        data_base64: empty_b64,
                    },
                ],
            })
            .await
            .map_err(|e| format!("send with attachments failed: {e}"))?;

        let tx = require_single_tx(
            &env.smtp.transmissions(),
            "binary and zero-byte attachments",
        )?;
        let raw_text = tx.raw_text();
        if !raw_text.contains("bin.dat") {
            return Err("SMTP MIME missing `bin.dat` attachment filename".to_string());
        }
        if !raw_text.contains("empty.txt") {
            return Err("SMTP MIME missing `empty.txt` attachment filename".to_string());
        }
        if !strip_whitespace(&raw_text).contains(&bin_b64) {
            return Err(format!(
                "SMTP MIME missing exact Base64 payload `{bin_b64}` for `bin.dat`"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_draft_save_and_sync(
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        env.sync().await?;

        let _receipt = env
            .driver
            .save_draft(DraftInput {
                to: vec!["alice@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Draft memo".to_string(),
                body: "Work in progress.".to_string(),
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("save_draft failed: {e}"))?;

        if !env.smtp.transmissions().is_empty() {
            return Err("saving a draft must not transmit via SMTP".to_string());
        }

        if caps.draft_sync {
            env.sync().await?;
            if !env.smtp.transmissions().is_empty() {
                return Err("syncing a draft must not transmit via SMTP".to_string());
            }
            let drafts = env
                .store
                .folder_snapshot("Drafts")
                .ok_or_else(|| "missing server Drafts snapshot".to_string())?;
            if drafts.messages.len() != 1 {
                return Err(format!(
                    "expected 1 message in server Drafts, found {}",
                    drafts.messages.len()
                ));
            }
            let stored = &drafts.messages[0];
            if !stored
                .flags
                .iter()
                .any(|f| f.eq_ignore_ascii_case("\\Draft"))
            {
                return Err(format!(
                    "server draft missing \\Draft flag: {:?}",
                    stored.flags
                ));
            }
            if !raw_contains_text_or_b64(&stored.raw, "Work in progress.") {
                return Err("server draft body missing `Work in progress.`".to_string());
            }
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_draft_update_and_delete_no_duplicates(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        env.sync().await?;

        let created = env
            .driver
            .save_draft(DraftInput {
                to: vec!["alice@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Draft lifecycle".to_string(),
                body: "Version 1".to_string(),
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("save_draft failed: {e}"))?;

        let updated = env
            .driver
            .update_draft(
                created.draft_id,
                DraftInput {
                    to: vec!["alice@example.org".to_string()],
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: "Draft lifecycle".to_string(),
                    body: "Version 2".to_string(),
                    attachments: Vec::new(),
                },
            )
            .await
            .map_err(|e| format!("update_draft failed: {e}"))?;

        env.sync().await?;
        if !env.smtp.transmissions().is_empty() {
            return Err("draft save/update must not transmit via SMTP".to_string());
        }

        let drafts_after_update = env
            .store
            .folder_snapshot("Drafts")
            .ok_or_else(|| "missing server Drafts snapshot".to_string())?;
        if drafts_after_update.messages.len() != 1 {
            return Err(format!(
                "expected exactly 1 draft in server Drafts after update, found {}",
                drafts_after_update.messages.len()
            ));
        }
        let stored = &drafts_after_update.messages[0];
        if !raw_contains_text_or_b64(&stored.raw, "Version 2") {
            return Err("updated draft in server Drafts missing `Version 2`".to_string());
        }
        if raw_contains_text_or_b64(&stored.raw, "Version 1") {
            return Err(
                "updated draft in server Drafts still contains stale `Version 1`".to_string(),
            );
        }

        env.driver
            .delete_draft(updated.draft_id)
            .await
            .map_err(|e| format!("delete_draft failed: {e}"))?;
        env.sync().await?;

        let drafts_after_delete = env
            .store
            .folder_snapshot("Drafts")
            .ok_or_else(|| "missing server Drafts snapshot after delete".to_string())?;
        if !drafts_after_delete.messages.is_empty() {
            return Err(format!(
                "expected 0 drafts in server Drafts after delete, found {}",
                drafts_after_delete.messages.len()
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_line_length_998_folding(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        let long_body = "A".repeat(1500);
        let long_subject = "LongSubject ".repeat(100);

        env.driver
            .send(SendInput {
                to: vec!["bob@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: long_subject,
                body: long_body,
                html_body: None,
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("send with long lines failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "998-octet line folding")?;
        if tx.max_wire_line_len > 998 {
            return Err(format!(
                "SMTP wire DATA exceeded RFC 5322 998-octet line limit: max_wire_line_len={}",
                tx.max_wire_line_len
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_smtp_dot_stuffing_and_strict_crlf(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;
        env.driver
            .send(SendInput {
                to: vec!["bob@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Dot stuffing test".to_string(),
                body: "First line\n.\nSECOND_HALF_AFTER_DOT\n..double-dot".to_string(),
                html_body: None,
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("send dot-stuffing payload failed: {e}"))?;

        let tx = require_single_tx(&env.smtp.transmissions(), "smtp dot-stuffing")?;
        if tx.had_bare_lf || tx.had_bare_cr {
            return Err(format!(
                "SMTP wire DATA violated strict CRLF: had_bare_lf={}, had_bare_cr={}",
                tx.had_bare_lf, tx.had_bare_cr
            ));
        }
        let raw_text = tx.raw_text();
        if !raw_text.contains("SECOND_HALF_AFTER_DOT") {
            return Err(
                "SMTP DATA truncated at leading `.` line (missing `SECOND_HALF_AFTER_DOT`)"
                    .to_string(),
            );
        }
        if !raw_text.contains("..double-dot") && !raw_text.contains("=2E.double-dot") {
            return Err(
                "SMTP DATA lost leading dot on `..double-dot` line (missing proper dot-stuffing)"
                    .to_string(),
            );
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_smtp_4xx_defer_vs_5xx_permanent(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        env.setup_default().await?;

        let make_msg = || SendInput {
            to: vec!["bob@example.org".to_string()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Fault handling probe".to_string(),
            body: "Checking 4xx/5xx error propagation.".to_string(),
            html_body: None,
            attachments: Vec::new(),
        };

        env.smtp.faults().arm_4xx_defer_once();
        if env.driver.send(make_msg()).await.is_ok() {
            return Err("driver reported success on SMTP 451 temporary deferral".to_string());
        }
        if !env.smtp.transmissions().is_empty() {
            return Err("unexpected SMTP transmission recorded after 451 deferral".to_string());
        }

        env.smtp.faults().arm_5xx_reject_once();
        if env.driver.send(make_msg()).await.is_ok() {
            return Err("driver reported success on SMTP 550 permanent rejection".to_string());
        }
        if !env.smtp.transmissions().is_empty() {
            return Err("unexpected SMTP transmission recorded after 550 rejection".to_string());
        }

        env.driver
            .send(make_msg())
            .await
            .map_err(|e| format!("clean retry send failed: {e}"))?;
        let _tx = require_single_tx(&env.smtp.transmissions(), "clean retry after 4xx/5xx")?;
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_smtp_partial_rcpt_rejection(driver_cmd: &str) -> Result<(), String> {
    let smtp_profile = SmtpProfile {
        reject_rcpt_patterns: vec!["bad@".to_string()],
        ..SmtpProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        smtp_profile,
        false,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.setup_default().await?;
        let send_res = env
            .driver
            .send(SendInput {
                to: vec![
                    "good@example.org".to_string(),
                    "bad@example.org".to_string(),
                ],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Partial RCPT rejection".to_string(),
                body: "One recipient should fail with 550.".to_string(),
                html_body: None,
                attachments: Vec::new(),
            })
            .await;
        if send_res.is_ok() {
            return Err(
                "driver reported success even though `bad@example.org` was rejected with 550"
                    .to_string(),
            );
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_mboxrd_export_from_escaping(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res = async {
        let eml = make_simple_eml(
            "Alice <alice@example.org>",
            "mboxrd From escaping",
            "<mboxrd-1@conformance.test>",
            "Tue, 15 Dec 2026 09:45:00 +0000",
            "",
            "From Alice at noon\r\n>From Bob earlier\r\nNormal line",
        );
        env.store
            .deliver("INBOX", eml, &[], "15-Dec-2026 09:45:00 +0000");
        env.setup_default().await?;
        env.sync().await?;

        let exported = env
            .driver
            .export_mbox(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("export_mbox failed: {e}"))?;
        if !exported.mbox.starts_with("From ") {
            return Err("exported mboxrd does not start with `From ` envelope line".to_string());
        }
        let lines: Vec<&str> = exported
            .mbox
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .collect();
        if lines.iter().skip(1).any(|&l| l == "From Alice at noon") {
            return Err("body line `From Alice at noon` was left unescaped in mboxrd".to_string());
        }
        if !lines.contains(&">From Alice at noon") {
            return Err(
                "expected `From Alice at noon` to be escaped as `>From Alice at noon`".to_string(),
            );
        }
        if !lines.contains(&">>From Bob earlier") {
            return Err(
                "expected `>From Bob earlier` to be escaped as `>>From Bob earlier`".to_string(),
            );
        }
        if !lines.contains(&"Normal line") {
            return Err("expected `Normal line` in exported mboxrd".to_string());
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

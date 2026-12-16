//! Optional profile conformance test cases: iMIP, JMAP, POP3, and OpenPGP/S/MIME crypto MIME.

use crate::cases::{contains_ascii_ci, find_by_msgid, CaseEnv};
use crate::fixtures::{
    MSG_IMIP_INVITE, MSG_MULTIPART_ATTACH, MSG_PGP_ENCRYPTED, MSG_PGP_SIGNED, MSG_PLAIN_1,
    MSG_RFC2047_UTF8, MSG_SMIME_SIGNED_WRAPPED,
};
use crate::mailbox::{normalize_message_id, ImapProfile};
use crate::protocol::{DriverCapabilities, MutationAction, SendInput};
use crate::smtp_server::SmtpProfile;

/// Dispatch an opt-in profile conformance case (iMIP, JMAP, POP3, Crypto MIME) by ID.
pub(crate) async fn run(
    case_id: &str,
    _caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "imip.parse_icalendar_request" => Some(imip_parse_icalendar_request(driver_cmd).await),
        "imip.send_calendar_reply_rsvp" => Some(imip_send_calendar_reply_rsvp(driver_cmd).await),
        "jmap.session_discovery_and_mail_sync" => {
            Some(jmap_session_discovery_and_mail_sync(driver_cmd).await)
        }
        "jmap.cannot_calculate_changes_recovery" => {
            Some(jmap_cannot_calculate_changes_recovery(driver_cmd).await)
        }
        "jmap.email_submission_set" => Some(jmap_email_submission_set(driver_cmd).await),
        "pop3.uidl_sync_and_leave_on_server" => {
            Some(pop3_uidl_sync_and_leave_on_server(driver_cmd).await)
        }
        "pop3.dele_commit_on_quit" => Some(pop3_dele_commit_on_quit(driver_cmd).await),
        "crypto.pgp_signed_and_encrypted_passthrough" => {
            Some(crypto_pgp_signed_and_encrypted_passthrough(driver_cmd).await)
        }
        "crypto.smime_wrapped_signature_boundary" => {
            Some(crypto_smime_wrapped_signature_boundary(driver_cmd).await)
        }
        _ => None,
    }
}

async fn imip_parse_icalendar_request(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_IMIP_INVITE.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 13:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<imip-req-1@conformance.test>")
            .ok_or_else(|| format!("missing <imip-req-1@conformance.test> in INBOX: {msgs:?}"))?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        let Some(ref cal) = detail.calendar else {
            return Err("expected detail.calendar to be Some for iMIP invite".to_string());
        };
        if !cal
            .method
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("REQUEST"))
        {
            return Err(format!("expected calendar.method == REQUEST, got {cal:?}"));
        }
        if cal.uid.as_deref() != Some("invite-2026-01@conformance.test") {
            return Err(format!(
                "expected calendar.uid == invite-2026-01@conformance.test, got {cal:?}"
            ));
        }
        if !cal
            .summary
            .as_deref()
            .is_some_and(|s| s.contains("Architecture Review"))
        {
            return Err(format!(
                "expected calendar.summary containing 'Architecture Review', got {cal:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn imip_send_calendar_reply_rsvp(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_IMIP_INVITE.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 13:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary = find_by_msgid(&msgs, "<imip-req-1@conformance.test>")
            .ok_or_else(|| format!("missing <imip-req-1@conformance.test> in INBOX: {msgs:?}"))?;

        env.driver
            .reply_invite(summary.id.clone(), "ACCEPTED".to_string())
            .await
            .map_err(|e| format!("reply_invite failed: {e}"))?;

        let txs = env.smtp.transmissions();
        if txs.len() != 1 {
            return Err(format!(
                "expected 1 SMTP transmission for iMIP reply, got {}",
                txs.len()
            ));
        }
        let tx = &txs[0];
        if !tx
            .rcpt_to
            .iter()
            .any(|r| contains_ascii_ci(r, "alice@example.org"))
        {
            return Err(format!(
                "expected iMIP reply RCPT TO alice@example.org, got {:?}",
                tx.rcpt_to
            ));
        }
        let raw = tx.raw_text();
        if !contains_ascii_ci(&raw, "text/calendar") {
            return Err(format!("iMIP reply SMTP DATA missing `text/calendar`:\n{raw}"));
        }
        let decoded_ics = extract_decoded_calendar_part(&raw).unwrap_or_else(|| raw.clone());
        let unfolded_ics = decoded_ics
            .replace("\r\n ", "")
            .replace("\r\n\t", "")
            .replace("\n ", "")
            .replace("\n\t", "");
        for required in [
            "METHOD:REPLY",
            "UID:invite-2026-01@conformance.test",
            "PARTSTAT=ACCEPTED",
        ] {
            if !contains_ascii_ci(&unfolded_ics, required) {
                return Err(format!(
                    "iMIP reply SMTP DATA missing `{required}` (decoded ICS:\n{unfolded_ics}):\n{raw}"
                ));
            }
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

fn extract_decoded_calendar_part(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let ct_pos = lower.find("text/calendar")?;
    let part_start = raw[..ct_pos].rfind("\r\n--").map_or(0, |p| p + 2);
    let rest = &raw[part_start..];
    let (headers, after_hdrs) = rest
        .split_once("\r\n\r\n")
        .or_else(|| rest.split_once("\n\n"))?;
    let body_end = after_hdrs
        .find("\r\n--")
        .or_else(|| after_hdrs.find("\n--"))
        .unwrap_or(after_hdrs.len());
    let body = &after_hdrs[..body_end];
    let cte = headers
        .lines()
        .find_map(|line| {
            let (name, val) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-transfer-encoding")
                .then(|| val.trim().to_ascii_lowercase())
        })
        .unwrap_or_default();
    if cte == "quoted-printable" {
        Some(decode_qp(body))
    } else if cte == "base64" {
        use base64::Engine as _;
        let compact: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(compact)
            .ok()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    } else {
        Some(body.to_string())
    }
}

fn decode_qp(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 2 < bytes.len() && bytes[i + 1] == b'\r' && bytes[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() {
                if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

async fn jmap_session_discovery_and_mail_sync(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        SmtpProfile::default(),
        false,
        false,
        true,
        false,
    )
    .await?;
    let res: Result<(), String> = async {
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
        if msgs.len() != 2
            || find_by_msgid(&msgs, "<core-plain-1@conformance.test>").is_none()
            || find_by_msgid(&msgs, "<core-multi-1@conformance.test>").is_none()
        {
            return Err(format!(
                "JMAP sync expected exact 2 INBOX messages (plain, multi), got: {msgs:?}"
            ));
        }

        let jmap = env
            .jmap
            .as_ref()
            .ok_or_else(|| "missing loopback JMAP server".to_string())?;
        if jmap.session_fetches() == 0 || jmap.api_calls() == 0 {
            return Err(format!(
                "expected JMAP session discovery and API calls, observed sessions={} api_calls={}",
                jmap.session_fetches(),
                jmap.api_calls()
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn jmap_cannot_calculate_changes_recovery(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        SmtpProfile::default(),
        false,
        false,
        true,
        false,
    )
    .await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_PLAIN_1.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:00:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let before = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("initial list_messages failed: {e}"))?;
        if before.len() != 1
            || find_by_msgid(&before, "<core-plain-1@conformance.test>").is_none()
        {
            return Err(format!(
                "expected 1 INBOX message before cannotCalculateChanges, got: {before:?}"
            ));
        }

        env.store.arm_jmap_cannot_calculate_changes();
        env.store.deliver(
            "INBOX",
            MSG_RFC2047_UTF8.as_bytes().to_vec(),
            &["\\Seen"],
            "15-Dec-2026 09:15:00 +0000",
        );
        env.sync().await?;

        let jmap = env
            .jmap
            .as_ref()
            .ok_or_else(|| "missing loopback JMAP server".to_string())?;
        if jmap.cannot_calc_returned() == 0 {
            return Err(
                "JMAP server never returned cannotCalculateChanges (client skipped Email/changes)"
                    .to_string(),
            );
        }

        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-recovery list_messages failed: {e}"))?;
        if after.len() != 2
            || find_by_msgid(&after, "<core-plain-1@conformance.test>").is_none()
            || find_by_msgid(&after, "<core-utf8-1@conformance.test>").is_none()
        {
            return Err(format!(
                "expected exact 2 messages after JMAP cannotCalculateChanges recovery, got: {after:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn jmap_email_submission_set(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        SmtpProfile::default(),
        false,
        false,
        true,
        false,
    )
    .await?;
    let res: Result<(), String> = async {
        env.setup_default().await?;
        env.driver
            .send(SendInput {
                to: vec!["bob@example.org".to_string()],
                cc: vec![],
                bcc: vec![],
                subject: "JMAP hello".to_string(),
                body: "Sent via JMAP.".to_string(),
                html_body: None,
                attachments: vec![],
            })
            .await
            .map_err(|e| format!("JMAP send failed: {e}"))?;

        let subs = env
            .jmap
            .as_ref()
            .ok_or_else(|| "missing loopback JMAP server".to_string())?
            .submissions();
        if subs.len() != 1 {
            return Err(format!(
                "expected 1 JMAP EmailSubmission/set record, got {}: {subs:?}",
                subs.len()
            ));
        }
        if !subs[0]
            .rcpt_to
            .iter()
            .any(|r| contains_ascii_ci(r, "bob@example.org"))
        {
            return Err(format!(
                "expected JMAP submission rcpt_to containing bob@example.org, got {:?}",
                subs[0].rcpt_to
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn pop3_uidl_sync_and_leave_on_server(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        SmtpProfile::default(),
        false,
        true,
        false,
        false,
    )
    .await?;
    let res: Result<(), String> = async {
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

        let first = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("first POP3 list_messages failed: {e}"))?;
        if first.len() != 2 {
            return Err(format!(
                "expected 2 messages after first POP3 sync, got {}: {first:?}",
                first.len()
            ));
        }

        env.sync().await?;

        let second = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("second POP3 list_messages failed: {e}"))?;
        if second.len() != 2 {
            return Err(format!(
                "expected 2 messages after repeated POP3 sync (no duplicates), got {}: {second:?}",
                second.len()
            ));
        }

        let srv_count = env
            .store
            .folder_snapshot("INBOX")
            .map(|f| f.messages.len())
            .unwrap_or(0);
        if srv_count != 2 {
            return Err(format!(
                "expected leave-on-server to preserve 2 messages in server INBOX, got {srv_count}"
            ));
        }

        let pop3 = env
            .pop3
            .as_ref()
            .ok_or_else(|| "missing loopback POP3 server".to_string())?;
        if pop3.uidl_calls() < 2 {
            return Err(format!(
                "expected at least 2 POP3 UIDL calls across repeated syncs, observed {}",
                pop3.uidl_calls()
            ));
        }
        if pop3.retr_calls() != 2 {
            return Err(format!(
                "expected exactly 2 POP3 RETR calls (no re-fetch on second sync), observed {}",
                pop3.retr_calls()
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn pop3_dele_commit_on_quit(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        SmtpProfile::default(),
        false,
        true,
        false,
        false,
    )
    .await?;
    let res: Result<(), String> = async {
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
        let plain_id = find_by_msgid(&msgs, "<core-plain-1@conformance.test>")
            .ok_or_else(|| format!("missing <core-plain-1@conformance.test> in INBOX: {msgs:?}"))?
            .id
            .clone();

        env.driver
            .mutate(plain_id, MutationAction::DeletePermanent)
            .await
            .map_err(|e| format!("DeletePermanent failed: {e}"))?;
        env.sync().await?;

        let srv_inbox = env
            .store
            .folder_snapshot("INBOX")
            .ok_or_else(|| "missing server INBOX".to_string())?;
        let srv_remaining_ok = srv_inbox.messages.len() == 1
            && srv_inbox.messages[0]
                .message_id
                .as_deref()
                .map(normalize_message_id)
                .as_deref()
                == Some("core-multi-1@conformance.test");
        if !srv_remaining_ok {
            return Err(format!(
                "expected server INBOX to have exact 1 remaining message <core-multi-1@conformance.test>, got: {:?}",
                srv_inbox
                    .messages
                    .iter()
                    .map(|m| &m.message_id)
                    .collect::<Vec<_>>()
            ));
        }

        let pop3 = env
            .pop3
            .as_ref()
            .ok_or_else(|| "missing loopback POP3 server".to_string())?;
        if pop3.dele_commits() < 1 {
            return Err(
                "POP3 server recorded zero DELE+QUIT commits (deletion did not happen over POP3)"
                    .to_string(),
            );
        }

        let after = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("post-delete list_messages failed: {e}"))?;
        if after.len() != 1
            || find_by_msgid(&after, "<core-multi-1@conformance.test>").is_none()
        {
            return Err(format!(
                "expected client INBOX to have exact 1 message <core-multi-1@conformance.test>, got: {after:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn crypto_pgp_signed_and_encrypted_passthrough(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_PGP_SIGNED.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 13:05:00 +0000",
        );
        env.store.deliver(
            "INBOX",
            MSG_PGP_ENCRYPTED.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 13:10:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;

        let signed_summary = find_by_msgid(&msgs, "<crypto-pgp-signed@conformance.test>")
            .ok_or_else(|| {
                format!("missing <crypto-pgp-signed@conformance.test> in INBOX: {msgs:?}")
            })?;
        let signed_detail = env
            .driver
            .read_message(signed_summary.id.clone())
            .await
            .map_err(|e| format!("read_message(pgp-signed) failed: {e}"))?;
        if !signed_detail.body_text.contains("SIGNED_BODY_TOKEN") {
            return Err(format!(
                "OpenPGP multipart/signed body_text missed SIGNED_BODY_TOKEN: `{}`",
                signed_detail.body_text
            ));
        }

        let enc_summary =
            find_by_msgid(&msgs, "<crypto-pgp-enc@conformance.test>").ok_or_else(|| {
                format!("missing <crypto-pgp-enc@conformance.test> in INBOX: {msgs:?}")
            })?;
        let _ = env
            .driver
            .read_message(enc_summary.id.clone())
            .await
            .map_err(|e| format!("read_message(pgp-encrypted) failed: {e}"))?;

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn crypto_smime_wrapped_signature_boundary(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_SMIME_SIGNED_WRAPPED.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 13:15:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let msgs = env
            .driver
            .list_messages(Some("INBOX".to_string()))
            .await
            .map_err(|e| format!("list_messages failed: {e}"))?;
        let summary =
            find_by_msgid(&msgs, "<crypto-smime-wrap@conformance.test>").ok_or_else(|| {
                format!("missing <crypto-smime-wrap@conformance.test> in INBOX: {msgs:?}")
            })?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.body_text.contains("SIGNED_INNER_ONLY") {
            return Err(format!(
                "wrapped S/MIME body_text missed SIGNED_INNER_ONLY: `{}`",
                detail.body_text
            ));
        }
        if detail.auth_results.as_ref().is_some_and(|a| a.trusted) {
            return Err(format!(
                "wrapped S/MIME message must not report auth_results.trusted=true: {:?}",
                detail.auth_results
            ));
        }
        if detail.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("x-smime-verified") && v.eq_ignore_ascii_case("full")
        }) {
            return Err(format!(
                "wrapped S/MIME message falsely reported x-smime-verified=full: {:?}",
                detail.headers
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

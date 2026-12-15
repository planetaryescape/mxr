//! Modern EAI (RFC 6531, RFC 6532, RFC 6855) conformance test cases.

use crate::cases::{contains_ascii_ci, find_by_msgid, CaseEnv};
use crate::driver::DriverError;
use crate::fixtures::MSG_RFC6532_RAW_UTF8;
use crate::mailbox::ImapProfile;
use crate::protocol::{DriverCapabilities, SendInput};
use crate::smtp_server::SmtpProfile;

/// Dispatch a modern EAI profile conformance case by ID.
pub(crate) async fn run(
    case_id: &str,
    _caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "eai.rfc6532_raw_utf8_headers" => Some(rfc6532_raw_utf8_headers(driver_cmd).await),
        "eai.imap_utf8_accept_and_utf8_folders" => {
            Some(imap_utf8_accept_and_utf8_folders(driver_cmd).await)
        }
        "eai.smtp_utf8_negotiation_and_refusal" => {
            Some(smtp_utf8_negotiation_and_refusal(driver_cmd).await)
        }
        _ => None,
    }
}

async fn rfc6532_raw_utf8_headers(driver_cmd: &str) -> Result<(), String> {
    let mut env = CaseEnv::start_plain(driver_cmd).await?;
    let res: Result<(), String> = async {
        env.store.deliver(
            "INBOX",
            MSG_RFC6532_RAW_UTF8.as_bytes().to_vec(),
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
        let summary =
            find_by_msgid(&msgs, "<core-raw-utf8@conformance.test>").ok_or_else(|| {
                format!("missing <core-raw-utf8@conformance.test> in INBOX: {msgs:?}")
            })?;
        let detail = env
            .driver
            .read_message(summary.id.clone())
            .await
            .map_err(|e| format!("read_message failed: {e}"))?;

        if !detail.from.contains("Søren") || !contains_ascii_ci(&detail.from, "soren@example.dk") {
            return Err(format!(
                "From header did not preserve raw UTF-8 Søren and soren@example.dk: `{}`",
                detail.from
            ));
        }
        if !detail.subject.contains("Café")
            || !detail.subject.contains("東京")
            || !detail.subject.contains('🚀')
        {
            return Err(format!(
                "Subject header did not preserve Café, 東京, and 🚀: `{}`",
                detail.subject
            ));
        }
        if !detail.body_text.contains("Søren") {
            return Err(format!(
                "body_text did not contain Søren: `{}`",
                detail.body_text
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn imap_utf8_accept_and_utf8_folders(driver_cmd: &str) -> Result<(), String> {
    let imap_profile = ImapProfile {
        enable_utf8_accept: true,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        imap_profile,
        SmtpProfile::default(),
        false,
        false,
        false,
        false,
    )
    .await?;
    let res: Result<(), String> = async {
        env.store.create_folder("東京ニュース");
        env.store.deliver(
            "東京ニュース",
            MSG_RFC6532_RAW_UTF8.as_bytes().to_vec(),
            &[],
            "15-Dec-2026 09:20:00 +0000",
        );
        env.setup_default().await?;
        env.sync().await?;

        let log = env.store.command_log();
        if !log
            .iter()
            .any(|c| contains_ascii_ci(c, "ENABLE UTF8=ACCEPT"))
        {
            return Err(format!(
                "IMAP session did not negotiate ENABLE UTF8=ACCEPT: {log:?}"
            ));
        }

        let msgs = env
            .driver
            .list_messages(Some("東京ニュース".to_string()))
            .await
            .map_err(|e| format!("list_messages('東京ニュース') failed: {e}"))?;
        if find_by_msgid(&msgs, "<core-raw-utf8@conformance.test>").is_none() {
            return Err(format!(
                "UTF-8 folder '東京ニュース' missed <core-raw-utf8@conformance.test>: {msgs:?}"
            ));
        }

        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn smtp_utf8_negotiation_and_refusal(driver_cmd: &str) -> Result<(), String> {
    let mut env_supported = CaseEnv::start_plain(driver_cmd).await?;
    let res_supported: Result<(), String> = async {
        env_supported.setup_default().await?;
        env_supported
            .driver
            .send(SendInput {
                to: vec!["josé@example.org".to_string()],
                cc: vec![],
                bcc: vec![],
                subject: "EAI SMTPUTF8 negotiation".to_string(),
                body: "Sending to internationalised local-part with SMTPUTF8 advertised."
                    .to_string(),
                html_body: None,
                attachments: vec![],
            })
            .await
            .map_err(|e| format!("send with SMTPUTF8 advertised failed: {e}"))?;

        let txs = env_supported.smtp.transmissions();
        if txs.len() != 1 {
            return Err(format!(
                "expected 1 captured SMTP transmission with SMTPUTF8, got {}",
                txs.len()
            ));
        }
        let tx = &txs[0];
        if !tx.rcpt_to.iter().any(|r| r.contains("josé@example.org")) {
            return Err(format!(
                "expected RCPT TO containing josé@example.org, got {:?}",
                tx.rcpt_to
            ));
        }
        if !tx
            .mail_params
            .split_whitespace()
            .any(|tok| tok.eq_ignore_ascii_case("SMTPUTF8"))
        {
            return Err(format!(
                "expected standalone SMTPUTF8 parameter in MAIL FROM, got `{}`",
                tx.mail_params
            ));
        }

        Ok(())
    }
    .await;
    env_supported.teardown().await;
    res_supported?;

    let smtp_no_utf8 = SmtpProfile {
        enable_smtputf8: false,
        ..SmtpProfile::default()
    };
    let mut env_refused = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        smtp_no_utf8,
        false,
        false,
        false,
        false,
    )
    .await?;
    let res_refused: Result<(), String> = async {
        env_refused.setup_default().await?;
        let send_res = env_refused
            .driver
            .send(SendInput {
                to: vec!["josé@example.org".to_string()],
                cc: vec![],
                bcc: vec![],
                subject: "EAI refusal without SMTPUTF8".to_string(),
                body: "Must refuse non-ASCII local-part when server lacks SMTPUTF8.".to_string(),
                html_body: None,
                attachments: vec![],
            })
            .await;

        match send_res {
            Ok(()) => {
                return Err(
                    "send to non-ASCII local-part josé@example.org succeeded despite SMTPUTF8 being disabled"
                        .to_string(),
                );
            }
            Err(DriverError::Remote { .. }) => {}
            Err(e) => {
                return Err(format!(
                    "driver crashed or timed out when refusing non-ASCII local-part: {e}"
                ));
            }
        }

        let txs = env_refused.smtp.transmissions();
        if !txs.is_empty() {
            return Err(format!(
                "expected zero SMTP transmissions when SMTPUTF8 is absent, got {txs:?}"
            ));
        }
        let sent_unsupported_env = env_refused.smtp.command_log().iter().any(|cmd| {
            let up = cmd.to_ascii_uppercase();
            (up.starts_with("MAIL FROM:") || up.starts_with("RCPT TO:"))
                && (!cmd.is_ascii() || up.contains("SMTPUTF8"))
        });
        if sent_unsupported_env {
            return Err(format!(
                "client emitted unsupported non-ASCII or SMTPUTF8 envelope command when server lacked SMTPUTF8: {:?}",
                env_refused.smtp.command_log()
            ));
        }

        Ok(())
    }
    .await;
    env_refused.teardown().await;
    res_refused
}

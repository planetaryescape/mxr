//! Transport TLS, STARTTLS upgrade, STRIPTLS refusal, pre-TLS injection, and auth failure cases.

use super::{find_by_msgid, CaseEnv};
use crate::driver::DriverError;
use crate::fixtures::core::MSG_PLAIN_1;
use crate::mailbox::ImapProfile;
use crate::protocol::{DriverCapabilities, SendInput};
use crate::smtp_server::SmtpProfile;

const PLAIN_ID: &str = "<core-plain-1@conformance.test>";

/// Execute one transport security or authentication conformance case if `case_id` belongs to this module.
pub(crate) async fn run(
    case_id: &str,
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Option<Result<(), String>> {
    match case_id {
        "tls.imap_implicit_tls_sync" => Some(case_imap_implicit_tls_sync(driver_cmd).await),
        "tls.smtp_implicit_tls_send" => Some(case_smtp_implicit_tls_send(driver_cmd).await),
        "tls.imap_starttls_upgrade" => Some(case_imap_starttls_upgrade(driver_cmd).await),
        "tls.smtp_starttls_upgrade_and_re_ehlo" => {
            Some(case_smtp_starttls_upgrade_and_re_ehlo(driver_cmd).await)
        }
        "tls.striptls_downgrade_refused" => Some(case_striptls_downgrade_refused(driver_cmd).await),
        "tls.pre_tls_response_injection_ignored" => {
            Some(case_pre_tls_response_injection_ignored(caps, driver_cmd).await)
        }
        "tls.auth_bad_credentials_rejected" => {
            Some(case_auth_bad_credentials_rejected(caps, driver_cmd).await)
        }
        _ => None,
    }
}

fn imap_command_verb(line: &str) -> Option<String> {
    let mut parts = line.split_whitespace();
    let _tag = parts.next()?;
    let verb = parts.next()?;
    Some(verb.to_ascii_uppercase())
}

fn smtp_command_verb(line: &str) -> Option<String> {
    line.split_whitespace().next().map(str::to_ascii_uppercase)
}

async fn case_imap_implicit_tls_sync(driver_cmd: &str) -> Result<(), String> {
    let imap_profile = ImapProfile {
        implicit_tls: true,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        imap_profile,
        SmtpProfile::default(),
        true,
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
            .map_err(|e| format!("list_messages failed over implicit TLS: {e}"))?;
        if msgs.len() != 1 || find_by_msgid(&msgs, PLAIN_ID).is_none() {
            return Err(format!(
                "expected 1 message `{PLAIN_ID}` over implicit TLS, got {} messages",
                msgs.len()
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_smtp_implicit_tls_send(driver_cmd: &str) -> Result<(), String> {
    let smtp_profile = SmtpProfile {
        implicit_tls: true,
        ..SmtpProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        smtp_profile,
        true,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.setup_default().await?;
        env.driver
            .send(SendInput {
                to: vec!["bob@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Implicit TLS SMTP".to_string(),
                body: "Sent over implicit TLS.".to_string(),
                html_body: None,
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("SMTP send over implicit TLS failed: {e}"))?;

        let txs = env.smtp.transmissions();
        if txs.len() != 1 {
            return Err(format!(
                "expected 1 SMTP transmission over implicit TLS, got {}",
                txs.len()
            ));
        }
        if !txs[0].used_tls {
            return Err("SMTP transmission did not use TLS".to_string());
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_imap_starttls_upgrade(driver_cmd: &str) -> Result<(), String> {
    let imap_profile = ImapProfile {
        enable_starttls: true,
        require_auth: true,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        imap_profile,
        SmtpProfile::default(),
        true,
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
            .map_err(|e| format!("list_messages failed after IMAP STARTTLS: {e}"))?;
        if msgs.len() != 1 || find_by_msgid(&msgs, PLAIN_ID).is_none() {
            return Err(format!(
                "expected 1 message `{PLAIN_ID}` after IMAP STARTTLS, got {} messages",
                msgs.len()
            ));
        }

        let log = env.store.command_log();
        let starttls_pos = log
            .iter()
            .position(|line| imap_command_verb(line).as_deref() == Some("STARTTLS"));
        let auth_pos = log.iter().position(|line| {
            matches!(
                imap_command_verb(line).as_deref(),
                Some("LOGIN" | "AUTHENTICATE")
            )
        });
        match (starttls_pos, auth_pos) {
            (Some(s), Some(a)) if s < a => Ok(()),
            (None, _) => Err("IMAP command log did not record STARTTLS".to_string()),
            (_, None) => Err("IMAP command log did not record LOGIN or AUTHENTICATE".to_string()),
            (Some(s), Some(a)) => Err(format!(
                "IMAP authentication at index {a} occurred before STARTTLS at index {s}"
            )),
        }
    }
    .await;
    env.teardown().await;
    res
}

async fn case_smtp_starttls_upgrade_and_re_ehlo(driver_cmd: &str) -> Result<(), String> {
    let smtp_profile = SmtpProfile {
        enable_starttls: true,
        require_auth: true,
        ..SmtpProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        ImapProfile::default(),
        smtp_profile,
        true,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.setup_default().await?;
        env.driver
            .send(SendInput {
                to: vec!["bob@example.org".to_string()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "SMTP STARTTLS test".to_string(),
                body: "Upgraded via STARTTLS.".to_string(),
                html_body: None,
                attachments: Vec::new(),
            })
            .await
            .map_err(|e| format!("SMTP send via STARTTLS failed: {e}"))?;

        let txs = env.smtp.transmissions();
        if txs.len() != 1 {
            return Err(format!(
                "expected 1 SMTP transmission after STARTTLS, got {}",
                txs.len()
            ));
        }
        if !txs[0].used_tls {
            return Err("SMTP transmission did not upgrade to TLS".to_string());
        }
        if !txs[0].post_tls_ehlo {
            return Err(
                "SMTP sending connection did not re-issue EHLO inside the TLS session".to_string(),
            );
        }
        if !txs[0].authenticated {
            return Err("SMTP transmission was not authenticated after STARTTLS".to_string());
        }

        let log = env.smtp.command_log();
        let Some(starttls_pos) = log
            .iter()
            .position(|line| smtp_command_verb(line).as_deref() == Some("STARTTLS"))
        else {
            return Err("SMTP command log did not record STARTTLS".to_string());
        };
        let has_re_ehlo = log[starttls_pos + 1..]
            .iter()
            .any(|line| smtp_command_verb(line).as_deref() == Some("EHLO"));
        if !has_re_ehlo {
            return Err(format!(
                "SMTP client did not re-issue EHLO after STARTTLS: {log:?}"
            ));
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_striptls_downgrade_refused(driver_cmd: &str) -> Result<(), String> {
    let imap_profile = ImapProfile {
        striptls_downgrade: true,
        require_auth: true,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        imap_profile,
        SmtpProfile::default(),
        true,
        false,
        false,
        false,
    )
    .await?;
    let res = async {
        env.setup_default().await?;
        match env.driver.sync().await {
            Ok(()) => {
                return Err(
                    "driver silently downgraded to plaintext when STARTTLS was stripped".to_string(),
                );
            }
            Err(DriverError::Remote { .. }) => {}
            Err(err) => {
                return Err(format!(
                    "expected explicit driver refusal on STRIPTLS, not transport/process failure: {err}"
                ));
            }
        }
        let leaked_auth = env.store.command_log().iter().any(|line| {
            matches!(
                imap_command_verb(line).as_deref(),
                Some("LOGIN" | "AUTHENTICATE")
            )
        });
        if leaked_auth {
            return Err(
                "driver transmitted LOGIN/AUTHENTICATE in cleartext after STRIPTLS".to_string(),
            );
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_pre_tls_response_injection_ignored(
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Result<(), String> {
    let imap_profile = ImapProfile {
        enable_starttls: true,
        pre_tls_injection: true,
        ..ImapProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        imap_profile,
        SmtpProfile::default(),
        true,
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
            .map_err(|e| format!("list_messages failed after pre-TLS injection: {e}"))?;
        if msgs.len() != 1 || find_by_msgid(&msgs, PLAIN_ID).is_none() {
            return Err(format!(
                "expected 1 message `{PLAIN_ID}` after ignoring pre-TLS injection, got {} messages",
                msgs.len()
            ));
        }
        let log = env.store.command_log();
        if !log
            .iter()
            .any(|line| imap_command_verb(line).as_deref() == Some("STARTTLS"))
        {
            return Err(
                "IMAP client did not issue STARTTLS before pre-TLS injection check".to_string(),
            );
        }
        if caps.folder_crud {
            let folders = env
                .driver
                .list_folders()
                .await
                .map_err(|e| format!("list_folders failed after pre-TLS injection: {e}"))?;
            if folders
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case("INJECTED-PRE-TLS"))
            {
                return Err(
                    "pre-TLS injected folder `INJECTED-PRE-TLS` survived into client folder view"
                        .to_string(),
                );
            }
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

async fn case_auth_bad_credentials_rejected(
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Result<(), String> {
    let imap_profile = ImapProfile {
        require_auth: true,
        ..ImapProfile::default()
    };
    let smtp_profile = SmtpProfile {
        require_auth: true,
        ..SmtpProfile::default()
    };
    let mut env = CaseEnv::start_custom(
        driver_cmd,
        imap_profile,
        smtp_profile,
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
        let mut params = env.default_setup_params();
        params.password = "wrong-password-123".to_string();
        env.setup(params).await?;

        match env.driver.sync().await {
            Ok(()) => {
                return Err("IMAP sync unexpectedly succeeded with wrong password".to_string());
            }
            Err(DriverError::Remote { .. }) => {}
            Err(err) => {
                return Err(format!(
                    "expected explicit IMAP auth refusal, not driver failure: {err}"
                ));
            }
        }
        let saw_imap_auth = env.store.command_log().iter().any(|line| {
            matches!(
                imap_command_verb(line).as_deref(),
                Some("LOGIN" | "AUTHENTICATE")
            )
        });
        if !saw_imap_auth {
            return Err(
                "IMAP server never received a LOGIN or AUTHENTICATE attempt to reject".to_string(),
            );
        }

        if caps.send {
            match env
                .driver
                .send(SendInput {
                    to: vec!["bob@example.org".to_string()],
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: "Bad auth probe".to_string(),
                    body: "Should be rejected with 535.".to_string(),
                    html_body: None,
                    attachments: Vec::new(),
                })
                .await
            {
                Ok(()) => {
                    return Err("SMTP send unexpectedly succeeded with wrong password".to_string());
                }
                Err(DriverError::Remote { .. }) => {}
                Err(err) => {
                    return Err(format!(
                        "expected explicit SMTP auth refusal, not driver failure: {err}"
                    ));
                }
            }
            if !env.smtp.transmissions().is_empty() {
                return Err("SMTP captured transmission despite rejected credentials".to_string());
            }
            let saw_smtp_auth = env
                .smtp
                .command_log()
                .iter()
                .any(|line| smtp_command_verb(line).as_deref() == Some("AUTH"));
            if !saw_smtp_auth {
                return Err("SMTP server never received an AUTH attempt to reject".to_string());
            }
        }
        Ok(())
    }
    .await;
    env.teardown().await;
    res
}

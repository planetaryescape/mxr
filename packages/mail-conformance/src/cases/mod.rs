//! Conformance test case implementations grouped by profile.

mod compose_send;
mod core;
mod imap_sync;
mod mime_torture;
mod modern_eai;
mod opt_in;
mod safety;
mod search;
mod stateful_fuzz;
mod threading;
mod transport_tls;

use crate::driver::DriverProcess;
use crate::http_trap::HttpTrapHandle;
use crate::imap_server::ImapServerHandle;
use crate::jmap_server::JmapServerHandle;
use crate::mailbox::{normalize_message_id, ImapProfile, ShadowMailboxStore};
use crate::pop3_server::Pop3ServerHandle;
use crate::protocol::{DriverCapabilities, MessageSummary, SetupParams, ThreadView, TlsMode};
use crate::smtp_server::{SmtpProfile, SmtpServerHandle};
use crate::tls::LoopbackTls;
use base64::Engine as _;
use sha2::{Digest, Sha256};

/// Shared per-case loopback infrastructure and live driver subprocess.
pub(crate) struct CaseEnv {
    pub store: ShadowMailboxStore,
    pub imap: ImapServerHandle,
    pub smtp: SmtpServerHandle,
    pub http_trap: HttpTrapHandle,
    pub https_trap: Option<HttpTrapHandle>,
    pub pop3: Option<Pop3ServerHandle>,
    pub jmap: Option<JmapServerHandle>,
    pub tls: Option<LoopbackTls>,
    pub imap_profile: ImapProfile,
    pub smtp_profile: SmtpProfile,
    pub driver: DriverProcess,
}

impl CaseEnv {
    pub async fn start_plain(driver_cmd: &str) -> Result<Self, String> {
        Self::start_custom(
            driver_cmd,
            ImapProfile::default(),
            SmtpProfile::default(),
            false,
            false,
            false,
            false,
        )
        .await
    }

    pub async fn start_custom(
        driver_cmd: &str,
        imap_profile: ImapProfile,
        smtp_profile: SmtpProfile,
        with_tls: bool,
        with_pop3: bool,
        with_jmap: bool,
        with_https_trap: bool,
    ) -> Result<Self, String> {
        let tls = if with_tls || with_https_trap {
            Some(LoopbackTls::generate()?)
        } else {
            None
        };
        let store = ShadowMailboxStore::with_profile(imap_profile.clone());
        let imap = if with_tls {
            ImapServerHandle::start_with_tls(store.clone(), tls.clone()).await
        } else {
            ImapServerHandle::start(store.clone()).await
        }
        .map_err(|e| format!("failed to start loopback IMAP server: {e}"))?;

        let smtp = SmtpServerHandle::start_with_profile(
            smtp_profile.clone(),
            if with_tls { tls.clone() } else { None },
        )
        .await
        .map_err(|e| format!("failed to start loopback SMTP server: {e}"))?;

        let http_trap = HttpTrapHandle::start()
            .await
            .map_err(|e| format!("failed to start loopback HTTP trap: {e}"))?;

        let https_trap = if with_https_trap {
            let Some(ref cert) = tls else {
                return Err("missing TLS cert for HTTPS trap".to_string());
            };
            Some(
                HttpTrapHandle::start_tls(cert.clone())
                    .await
                    .map_err(|e| format!("failed to start loopback HTTPS trap: {e}"))?,
            )
        } else {
            None
        };

        let pop3 = if with_pop3 {
            Some(
                Pop3ServerHandle::start(store.clone())
                    .await
                    .map_err(|e| format!("failed to start loopback POP3 server: {e}"))?,
            )
        } else {
            None
        };

        let jmap = if with_jmap {
            Some(
                JmapServerHandle::start(store.clone())
                    .await
                    .map_err(|e| format!("failed to start loopback JMAP server: {e}"))?,
            )
        } else {
            None
        };

        let driver =
            DriverProcess::spawn(driver_cmd).map_err(|e| format!("failed to spawn driver: {e}"))?;

        Ok(Self {
            store,
            imap,
            smtp,
            http_trap,
            https_trap,
            pop3,
            jmap,
            tls,
            imap_profile,
            smtp_profile,
            driver,
        })
    }

    pub fn default_setup_params(&self) -> SetupParams {
        let imap_tls = if self.imap_profile.implicit_tls {
            TlsMode::ImplicitTls
        } else if self.imap_profile.enable_starttls || self.imap_profile.striptls_downgrade {
            TlsMode::StartTls
        } else {
            TlsMode::Plain
        };
        let smtp_tls = if self.smtp_profile.implicit_tls {
            TlsMode::ImplicitTls
        } else if self.smtp_profile.enable_starttls || self.smtp_profile.striptls_downgrade {
            TlsMode::StartTls
        } else {
            TlsMode::Plain
        };
        SetupParams {
            imap_host: "127.0.0.1".to_string(),
            imap_port: self.imap.port,
            smtp_host: "127.0.0.1".to_string(),
            smtp_port: self.smtp.port,
            username: self.imap_profile.expected_username.clone(),
            password: self.imap_profile.expected_password.clone(),
            email: "user@conformance.test".to_string(),
            aliases: vec!["user+alias@conformance.test".to_string()],
            imap_tls,
            smtp_tls,
            auth_required: self.imap_profile.require_auth || self.smtp_profile.require_auth,
            tls_cert_pem: self.tls.as_ref().map(|t| t.cert_pem.clone()),
            tls_cert_sha256: self.tls.as_ref().map(|t| t.cert_sha256.clone()),
            pop3_host: self.pop3.as_ref().map(|_| "127.0.0.1".to_string()),
            pop3_port: self.pop3.as_ref().map(|p| p.port),
            jmap_url: self.jmap.as_ref().map(JmapServerHandle::session_url),
        }
    }

    pub async fn setup(&mut self, params: SetupParams) -> Result<(), String> {
        self.driver
            .setup(params)
            .await
            .map_err(|e| format!("setup failed: {e}"))
    }

    pub async fn setup_default(&mut self) -> Result<(), String> {
        let params = self.default_setup_params();
        self.setup(params).await
    }

    pub async fn sync(&mut self) -> Result<(), String> {
        self.driver
            .sync()
            .await
            .map_err(|e| format!("sync failed: {e}"))
    }

    pub async fn teardown(self) {
        self.driver.teardown().await;
    }
}

/// Dispatch one catalog test case by ID.
pub async fn run_case(
    case_id: &str,
    caps: &DriverCapabilities,
    driver_cmd: &str,
) -> Result<(), String> {
    if let Some(res) = core::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = mime_torture::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = threading::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = imap_sync::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = compose_send::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = transport_tls::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = search::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = safety::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = modern_eai::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = stateful_fuzz::run(case_id, caps, driver_cmd).await {
        return res;
    }
    if let Some(res) = opt_in::run(case_id, caps, driver_cmd).await {
        return res;
    }
    Err(format!("unimplemented conformance case `{case_id}`"))
}

pub(crate) fn find_by_msgid<'a>(
    msgs: &'a [MessageSummary],
    target: &str,
) -> Option<&'a MessageSummary> {
    let want = normalize_message_id(target);
    msgs.iter().find(|m| {
        m.message_id.as_deref().map(normalize_message_id).as_deref() == Some(want.as_str())
    })
}

pub(crate) fn find_thread_for<'a>(
    threads: &'a [ThreadView],
    msgid: &str,
) -> Option<&'a ThreadView> {
    let want = normalize_message_id(msgid);
    threads.iter().find(|t| {
        t.message_ids
            .iter()
            .any(|id| normalize_message_id(id) == want)
    })
}

pub(crate) fn thread_contains(thread: &ThreadView, msgid: &str) -> bool {
    let want = normalize_message_id(msgid);
    thread
        .message_ids
        .iter()
        .any(|id| normalize_message_id(id) == want)
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn decode_base64_std(s: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .map_err(|e| format!("invalid base64 payload: {e}"))
}

pub(crate) fn encode_base64_std(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(crate) fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

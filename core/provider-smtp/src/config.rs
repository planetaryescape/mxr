#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use constant_time_eq::constant_time_eq_32;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::Arc;

type PasswordReader = Arc<dyn Fn(&str, &str) -> Result<String, SmtpError> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    Implicit,
    Starttls,
    None,
}

/// True for `localhost` and for literal loopback addresses. Names that merely
/// contain `127.` (`127.0.0.1.example.com`) and `0.0.0.0` are not loopback.
pub fn is_loopback_host(host: &str) -> bool {
    let host = host.trim();
    let literal = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(ip) = literal.parse::<IpAddr>() {
        return is_loopback_ip(ip);
    }
    host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
}

pub fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || is_mapped_loopback(v6),
    }
}

fn is_mapped_loopback(v6: Ipv6Addr) -> bool {
    v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
}

/// SHA-256 of a server's leaf certificate (DER).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CertFingerprint([u8; 32]);

impl CertFingerprint {
    pub fn of_der(der: &[u8]) -> Self {
        Self(Sha256::digest(der).into())
    }

    /// Parse 64 hex digits. Colons and whitespace between bytes are accepted so
    /// the value from `openssl x509 -fingerprint -sha256` can be pasted as is.
    pub fn parse(input: &str) -> Result<Self, SmtpError> {
        let digits: Vec<u8> = input
            .bytes()
            .filter(|b| *b != b':' && !b.is_ascii_whitespace())
            .collect();
        let invalid = || {
            SmtpError::Transport(
                "tls_cert_sha256 must be the SHA-256 of the server certificate as 64 hex digits"
                    .into(),
            )
        };
        if digits.len() != 64 {
            return Err(invalid());
        }
        let mut bytes = [0u8; 32];
        let (pairs, _) = digits.as_chunks::<2>();
        for (slot, [hi, lo]) in bytes.iter_mut().zip(pairs) {
            let hi = hex_value(*hi).ok_or_else(invalid)?;
            let lo = hex_value(*lo).ok_or_else(invalid)?;
            *slot = (hi << 4) | lo;
        }
        Ok(Self(bytes))
    }

    /// Constant time, so a probing server learns nothing from timing.
    pub fn matches(&self, other: &Self) -> bool {
        constant_time_eq_32(&self.0, &other.0)
    }
}

fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

impl fmt::Display for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for CertFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CertFingerprint({self})")
    }
}

#[derive(Clone, Deserialize)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Keyring reference (e.g., "mxr/work-smtp"). Looked up at runtime.
    pub password_ref: String,
    #[serde(default = "default_true")]
    pub auth_required: bool,
    #[serde(default = "default_true")]
    pub use_tls: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_mode: Option<TlsMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_cert_sha256: Option<String>,
    #[serde(skip, default = "default_password_cache")]
    password_cache: Arc<OnceCell<String>>,
    #[serde(skip, default = "default_password_reader")]
    password_reader: PasswordReader,
}

fn default_true() -> bool {
    true
}

fn default_password_cache() -> Arc<OnceCell<String>> {
    Arc::new(OnceCell::new())
}

fn default_password_reader() -> PasswordReader {
    Arc::new(|password_ref, _username| {
        Err(SmtpError::Keyring(format!(
            "credential resolver not configured for {password_ref}"
        )))
    })
}

impl SmtpConfig {
    pub fn new(
        host: String,
        port: u16,
        username: String,
        password_ref: String,
        auth_required: bool,
        use_tls: bool,
    ) -> Self {
        Self {
            host,
            port,
            username,
            password_ref,
            auth_required,
            use_tls,
            tls_mode: None,
            tls_cert_sha256: None,
            password_cache: default_password_cache(),
            password_reader: default_password_reader(),
        }
    }

    pub fn with_tls_mode(mut self, mode: Option<TlsMode>) -> Self {
        self.tls_mode = mode;
        self
    }

    pub fn with_tls_cert_sha256(mut self, tls_cert_sha256: Option<String>) -> Self {
        self.tls_cert_sha256 = tls_cert_sha256;
        self
    }

    pub fn resolved_tls_mode(&self) -> TlsMode {
        match self.tls_mode {
            Some(mode) => mode,
            None if !self.use_tls => TlsMode::None,
            None if self.port == 465 => TlsMode::Implicit,
            None => TlsMode::Starttls,
        }
    }

    pub fn pinned_fingerprint(&self) -> Result<Option<CertFingerprint>, SmtpError> {
        self.tls_cert_sha256
            .as_deref()
            .map(CertFingerprint::parse)
            .transpose()
    }

    pub fn with_password(mut self, password: String) -> Self {
        self.password_reader = Arc::new(move |_, _| Ok(password.clone()));
        self
    }

    pub fn with_password_reader(mut self, password_reader: PasswordReader) -> Self {
        self.password_reader = password_reader;
        self
    }

    /// Reject unusable configs at load time instead of at first send.
    ///
    /// Refusing `auth_required` over plaintext for non-loopback hosts is the
    /// primary guard against leaking credentials over cleartext.
    pub fn validate(&self) -> Result<(), SmtpError> {
        if self.host.trim().is_empty() {
            return Err(SmtpError::Transport("SMTP host must not be empty".into()));
        }
        if self.port == 0 {
            return Err(SmtpError::Transport("SMTP port must not be 0".into()));
        }
        let tls_mode = self.resolved_tls_mode();
        let pin = self.pinned_fingerprint()?;
        if pin.is_some() && tls_mode == TlsMode::None {
            return Err(SmtpError::Transport(
                "tls_cert_sha256 is set with plaintext SMTP (tls_mode=none): a certificate pin only applies to a TLS connection".into(),
            ));
        }
        if self.auth_required && tls_mode == TlsMode::None && !is_loopback_host(&self.host) {
            return Err(SmtpError::Transport(
                "refusing to send SMTP credentials over an unencrypted connection (auth_required with plaintext SMTP is only allowed for loopback hosts)".into(),
            ));
        }
        Ok(())
    }

    pub fn resolve_password(&self) -> Result<String, SmtpError> {
        self.password_cache
            .get_or_try_init(|| (self.password_reader)(&self.password_ref, &self.username))
            .cloned()
    }
}

impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password_ref", &self.password_ref)
            .field("auth_required", &self.auth_required)
            .field("use_tls", &self.use_tls)
            .field("tls_mode", &self.tls_mode)
            .field("tls_cert_sha256", &self.tls_cert_sha256)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SmtpError {
    #[error("Keyring error: {0}")]
    Keyring(String),
    #[error("SMTP transport error: {0}")]
    Transport(String),
    #[error("Message build error: {0}")]
    MessageBuild(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_cleartext_auth() {
        let config = SmtpConfig::new(
            "smtp.example.com".into(),
            587,
            "user".into(),
            "mxr/test".into(),
            true,
            false,
        );
        assert!(matches!(
            config.validate(),
            Err(SmtpError::Transport(msg)) if msg.contains("unencrypted")
        ));
    }

    #[test]
    fn validate_allows_loopback_plaintext_auth_and_rejects_spoofed_hosts() {
        for host in ["127.0.0.1", "localhost", "::1", "[::1]"] {
            let config = SmtpConfig::new(
                host.into(),
                1025,
                "user".into(),
                "mxr/test".into(),
                true,
                false,
            );
            assert!(
                config.validate().is_ok(),
                "loopback host {host} should allow plaintext auth"
            );
        }

        for host in ["127.0.0.1.example.com", "0.0.0.0", "smtp.example.com"] {
            let config = SmtpConfig::new(
                host.into(),
                1025,
                "user".into(),
                "mxr/test".into(),
                true,
                true,
            )
            .with_tls_mode(Some(TlsMode::None));
            assert!(
                config.validate().is_err(),
                "non-loopback host {host} must reject plaintext auth"
            );
        }
    }

    #[test]
    fn resolved_tls_mode_prefers_explicit_mode_over_port_heuristic() {
        let implicit_on_587 = SmtpConfig::new(
            "smtp.example.com".into(),
            587,
            "user".into(),
            "mxr/test".into(),
            true,
            false,
        )
        .with_tls_mode(Some(TlsMode::Implicit));
        assert_eq!(implicit_on_587.resolved_tls_mode(), TlsMode::Implicit);

        let starttls_on_465 = SmtpConfig::new(
            "smtp.example.com".into(),
            465,
            "user".into(),
            "mxr/test".into(),
            true,
            true,
        )
        .with_tls_mode(Some(TlsMode::Starttls));
        assert_eq!(starttls_on_465.resolved_tls_mode(), TlsMode::Starttls);

        let fallback_465 = SmtpConfig::new(
            "smtp.example.com".into(),
            465,
            "user".into(),
            "mxr/test".into(),
            true,
            true,
        );
        assert_eq!(fallback_465.resolved_tls_mode(), TlsMode::Implicit);

        let fallback_587 = SmtpConfig::new(
            "smtp.example.com".into(),
            587,
            "user".into(),
            "mxr/test".into(),
            true,
            true,
        );
        assert_eq!(fallback_587.resolved_tls_mode(), TlsMode::Starttls);
    }

    #[test]
    fn validate_checks_tls_cert_sha256_format_and_rejects_plaintext_pin() {
        let valid_pin = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let ok_config = SmtpConfig::new(
            "127.0.0.1".into(),
            1465,
            "user".into(),
            "mxr/test".into(),
            true,
            true,
        )
        .with_tls_mode(Some(TlsMode::Implicit))
        .with_tls_cert_sha256(Some(valid_pin.into()));
        assert!(ok_config.validate().is_ok());

        let bad_pin = SmtpConfig::new(
            "127.0.0.1".into(),
            1465,
            "user".into(),
            "mxr/test".into(),
            true,
            true,
        )
        .with_tls_cert_sha256(Some("not-a-pin".into()));
        assert!(bad_pin.validate().is_err());

        let plaintext_pin = SmtpConfig::new(
            "127.0.0.1".into(),
            1025,
            "user".into(),
            "mxr/test".into(),
            true,
            false,
        )
        .with_tls_cert_sha256(Some(valid_pin.into()));
        assert!(plaintext_pin.validate().is_err());
    }

    #[test]
    fn cert_fingerprint_parses_colons_and_matches_in_constant_time() {
        let fp = CertFingerprint::of_der(b"synthetic-smtp-cert-der");
        let hex = fp.to_string();
        assert_eq!(hex.len(), 64);

        let colon_separated = hex
            .as_bytes()
            .chunks(2)
            .map(|pair| std::str::from_utf8(pair).unwrap().to_ascii_uppercase())
            .collect::<Vec<_>>()
            .join(":");
        let parsed = CertFingerprint::parse(&colon_separated).unwrap();
        assert!(fp.matches(&parsed));

        let other = CertFingerprint::of_der(b"different-smtp-cert-der");
        assert!(!fp.matches(&other));
    }

    #[test]
    fn loopback_host_handles_ipv4_mapped_ipv6_and_rejects_non_loopback() {
        assert!(is_loopback_host("::ffff:127.0.0.1"));
        assert!(is_loopback_host("[::ffff:127.0.0.1]"));
        assert!(is_loopback_host("localhost."));
        assert!(!is_loopback_host("::ffff:192.0.2.1"));
        assert!(!is_loopback_host("example.com"));
    }

    #[test]
    fn validate_rejects_empty_host_zero_port_and_non_hex_fingerprint_digits() {
        let empty_host = SmtpConfig::new(
            "   ".into(),
            587,
            "user".into(),
            "mxr/test".into(),
            false,
            true,
        );
        assert!(matches!(
            empty_host.validate(),
            Err(SmtpError::Transport(msg)) if msg.contains("host must not be empty")
        ));

        let zero_port = SmtpConfig::new(
            "smtp.example.com".into(),
            0,
            "user".into(),
            "mxr/test".into(),
            false,
            true,
        );
        assert!(matches!(
            zero_port.validate(),
            Err(SmtpError::Transport(msg)) if msg.contains("port must not be 0")
        ));

        let non_hex_64 = "z".repeat(64);
        assert!(matches!(
            CertFingerprint::parse(&non_hex_64),
            Err(SmtpError::Transport(msg)) if msg.contains("64 hex digits")
        ));

        let fp = CertFingerprint::of_der(b"debug-der");
        assert!(format!("{fp:?}").starts_with("CertFingerprint("));
    }

    #[test]
    fn resolve_password_uses_default_error_and_caches_reader_after_transient_failure() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let unconfigured = SmtpConfig::new(
            "smtp.example.com".into(),
            587,
            "user".into(),
            "mxr/smtp-ref".into(),
            true,
            true,
        );
        assert!(matches!(
            unconfigured.resolve_password(),
            Err(SmtpError::Keyring(msg)) if msg.contains("mxr/smtp-ref")
        ));
        assert!(format!("{unconfigured:?}").contains("smtp.example.com"));

        let calls = Arc::new(AtomicUsize::new(0));
        let reader_calls = calls.clone();
        let configured = unconfigured.with_password_reader(Arc::new(move |_, _| {
            if reader_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(SmtpError::Keyring("locked".into()))
            } else {
                Ok("smtp-secret".into())
            }
        }));
        assert!(matches!(
            configured.resolve_password(),
            Err(SmtpError::Keyring(msg)) if msg == "locked"
        ));
        assert_eq!(
            configured.resolve_password().expect("second attempt"),
            "smtp-secret"
        );
        assert_eq!(
            configured.resolve_password().expect("cached attempt"),
            "smtp-secret"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}

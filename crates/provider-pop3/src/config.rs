//! Configuration and transport-security rules for the POP3 provider.

use std::fmt;
use std::net::{IpAddr, Ipv6Addr};

use serde::{Deserialize, Serialize};

use crate::client::CertFingerprint;
use crate::error::Pop3Error;

/// Transport encryption mode for a POP3 connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pop3TlsMode {
    /// Direct TLS from the first byte (typically port 995, RFC 8314).
    #[default]
    Implicit,
    /// Plaintext greeting followed by mandatory `STLS` upgrade (typically port 110, RFC 2595).
    Starttls,
    /// Unencrypted POP3. Allowed only for loopback hosts.
    None,
}

/// Configuration for connecting to and syncing a POP3 mailbox.
#[derive(Clone, Deserialize)]
pub struct Pop3Config {
    /// POP3 server hostname or IP literal.
    pub host: String,
    /// POP3 server TCP port (typically 995 for implicit TLS, 110 for STLS).
    pub port: u16,
    /// Mailbox username sent with `USER`.
    pub username: String,
    /// Mailbox password sent with `PASS`.
    pub password: String,
    /// Transport security mode.
    #[serde(default)]
    pub tls_mode: Pop3TlsMode,
    /// Optional hex SHA-256 leaf certificate pin (64 hex digits, colons/spaces allowed).
    #[serde(default)]
    pub tls_cert_sha256: Option<String>,
    /// Whether `USER`/`PASS` authentication must run before transaction commands.
    #[serde(default = "default_true")]
    pub auth_required: bool,
    /// Whether fetched messages remain on the server during `sync_messages`.
    #[serde(default = "default_true")]
    pub leave_on_server: bool,
}

const fn default_true() -> bool {
    true
}

impl Pop3Config {
    /// Create a POP3 config with implicit TLS, authentication required, and
    /// `leave_on_server = true`.
    pub fn new(
        host: impl Into<String>,
        port: u16,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            username: username.into(),
            password: password.into(),
            tls_mode: Pop3TlsMode::Implicit,
            tls_cert_sha256: None,
            auth_required: true,
            leave_on_server: true,
        }
    }

    /// Override the transport encryption mode.
    pub const fn with_tls_mode(mut self, tls_mode: Pop3TlsMode) -> Self {
        self.tls_mode = tls_mode;
        self
    }

    /// Pin the server's leaf certificate by SHA-256 hex fingerprint.
    pub fn with_tls_cert_sha256(
        mut self,
        tls_cert_sha256: Option<String>,
    ) -> Result<Self, Pop3Error> {
        if let Some(pin) = tls_cert_sha256.as_deref() {
            CertFingerprint::parse(pin)?;
        }
        self.tls_cert_sha256 = tls_cert_sha256;
        Ok(self)
    }

    /// Configure whether `USER`/`PASS` authentication is required.
    pub const fn with_auth_required(mut self, auth_required: bool) -> Self {
        self.auth_required = auth_required;
        self
    }

    /// Configure whether synced messages remain on the server (`true`) or are
    /// deleted with `DELE` after retrieval (`false`).
    pub const fn with_leave_on_server(mut self, leave_on_server: bool) -> Self {
        self.leave_on_server = leave_on_server;
        self
    }

    /// Validate host, port, TLS safety policy, and optional certificate pin.
    pub fn validate(&self) -> Result<(), Pop3Error> {
        if self.host.trim().is_empty() {
            return Err(Pop3Error::Config("POP3 host must not be empty".to_string()));
        }
        if self.port == 0 {
            return Err(Pop3Error::Config("POP3 port must be non-zero".to_string()));
        }
        if self.tls_mode == Pop3TlsMode::None && !is_loopback_host(&self.host) {
            return Err(Pop3Error::Connection(format!(
                "refusing to connect to {}:{} without TLS: plaintext POP3 is only allowed for \
                 loopback hosts (127.0.0.0/8, ::1, localhost). Use implicit TLS (port 995) or \
                 STLS (port 110).",
                self.host, self.port
            )));
        }
        if self.tls_mode == Pop3TlsMode::None && self.tls_cert_sha256.is_some() {
            return Err(Pop3Error::Config(
                "tls_cert_sha256 is set with tls_mode = none: a certificate pin only applies to \
                 a TLS connection"
                    .to_string(),
            ));
        }
        let _ = self.pinned_fingerprint()?;
        Ok(())
    }

    /// Parse the optional certificate pin, failing on malformed values.
    pub(crate) fn pinned_fingerprint(&self) -> Result<Option<CertFingerprint>, Pop3Error> {
        self.tls_cert_sha256
            .as_deref()
            .map(CertFingerprint::parse)
            .transpose()
    }
}

impl fmt::Debug for Pop3Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pop3Config")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("tls_mode", &self.tls_mode)
            .field("tls_cert_sha256", &self.tls_cert_sha256)
            .field("auth_required", &self.auth_required)
            .field("leave_on_server", &self.leave_on_server)
            .finish()
    }
}

/// True for `localhost` and literal loopback addresses (`127.0.0.0/8`, `::1`,
/// IPv4-mapped loopback). Names that merely contain `127.` and `0.0.0.0` are
/// not loopback.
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

pub(crate) fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || is_mapped_loopback(v6),
    }
}

fn is_mapped_loopback(v6: Ipv6Addr) -> bool {
    v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_host_detection_matches_expected_hosts() {
        for host in [
            "localhost",
            "LOCALHOST",
            "localhost.",
            "127.0.0.1",
            "127.10.20.30",
            "::1",
            "[::1]",
            "::ffff:127.0.0.1",
            " [::ffff:127.0.0.1] ",
        ] {
            assert!(is_loopback_host(host), "{host} should be loopback");
        }
        for host in [
            "pop.example.com",
            "127.0.0.1.example.com",
            "localhost.example.com",
            "0.0.0.0",
            "10.0.0.1",
            "192.168.1.1",
            "::",
            "",
        ] {
            assert!(!is_loopback_host(host), "{host} must not be loopback");
        }
    }

    #[test]
    fn rejects_plaintext_for_non_loopback_hosts() {
        let config = Pop3Config::new("pop.example.com", 110, "alice", "secret")
            .with_tls_mode(Pop3TlsMode::None);
        let err = config
            .validate()
            .expect_err("non-loopback plaintext must fail");
        assert!(matches!(err, Pop3Error::Connection(_)));
        assert!(err.to_string().contains("loopback"));
    }

    #[test]
    fn allows_plaintext_for_loopback_hosts() {
        let config =
            Pop3Config::new("127.0.0.1", 1100, "alice", "secret").with_tls_mode(Pop3TlsMode::None);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn debug_redacts_password() {
        let config = Pop3Config::new("pop.example.com", 995, "alice", "super-secret-password");
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("super-secret-password"));
        assert!(rendered.contains("[REDACTED]"));
    }
}

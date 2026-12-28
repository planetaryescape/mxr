#![cfg_attr(
    test,
    expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )
)]

use crate::error::ImapProviderError;
use crate::transport::CertFingerprint;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

type PasswordReader = Arc<dyn Fn(&str, &str) -> Result<String, ImapProviderError> + Send + Sync>;

pub const DEFAULT_MAX_CONNECTIONS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    Implicit,
    Starttls,
    None,
}

#[derive(Clone, Deserialize)]
pub struct ImapConfig {
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Keyring reference (e.g., "mxr/fastmail-imap"). Looked up at runtime.
    pub password_ref: String,
    #[serde(default = "default_true")]
    pub auth_required: bool,
    #[serde(default = "default_true")]
    pub use_tls: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_mode: Option<TlsMode>,
    #[serde(default = "default_max_connections")]
    pub max_connections: usize,
    /// Hex SHA-256 of the server's leaf certificate. When set, exactly that
    /// certificate is accepted (even self-signed) and nothing else.
    #[serde(default)]
    pub tls_cert_sha256: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_folder_name")]
    pub archive_folder: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_folder_name")]
    pub trash_folder: Option<String>,
    #[serde(skip, default = "default_password_cache")]
    password_cache: Arc<OnceCell<String>>,
    #[serde(skip, default = "default_password_reader")]
    password_reader: PasswordReader,
}

fn default_true() -> bool {
    true
}

fn default_max_connections() -> usize {
    DEFAULT_MAX_CONNECTIONS
}

fn default_password_cache() -> Arc<OnceCell<String>> {
    Arc::new(OnceCell::new())
}

pub(crate) fn normalize_optional_folder_name(value: Option<String>) -> Option<String> {
    value.and_then(|folder| {
        let trimmed = folder.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    })
}

fn deserialize_optional_folder_name<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(normalize_optional_folder_name(raw))
}

fn default_password_reader() -> PasswordReader {
    Arc::new(|password_ref, _username| {
        Err(ImapProviderError::Keyring(format!(
            "credential resolver not configured for {password_ref}"
        )))
    })
}

impl ImapConfig {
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
            max_connections: DEFAULT_MAX_CONNECTIONS,
            tls_cert_sha256: None,
            archive_folder: None,
            trash_folder: None,
            password_cache: default_password_cache(),
            password_reader: default_password_reader(),
        }
    }

    pub fn with_tls_mode(mut self, mode: Option<TlsMode>) -> Self {
        self.tls_mode = mode;
        self
    }

    /// Pin the server certificate. Rejects a malformed fingerprint now so a typo
    /// fails at config load, not on the first sync.
    pub fn with_tls_cert_sha256(
        mut self,
        tls_cert_sha256: Option<String>,
    ) -> Result<Self, ImapProviderError> {
        if let Some(value) = tls_cert_sha256.as_deref() {
            CertFingerprint::parse(value)?;
        }
        self.tls_cert_sha256 = tls_cert_sha256;
        Ok(self)
    }

    pub(crate) fn pinned_fingerprint(&self) -> Result<Option<CertFingerprint>, ImapProviderError> {
        self.tls_cert_sha256
            .as_deref()
            .map(CertFingerprint::parse)
            .transpose()
    }

    pub fn with_password(mut self, password: String) -> Self {
        self.password_reader = Arc::new(move |_, _| Ok(password.clone()));
        self
    }

    pub fn with_max_connections(mut self, max_connections: usize) -> Self {
        self.max_connections = max_connections.max(1);
        self
    }

    pub fn with_archive_folder(mut self, archive_folder: Option<String>) -> Self {
        self.archive_folder = normalize_optional_folder_name(archive_folder);
        self
    }

    pub fn with_trash_folder(mut self, trash_folder: Option<String>) -> Self {
        self.trash_folder = normalize_optional_folder_name(trash_folder);
        self
    }

    pub fn with_password_reader(mut self, password_reader: PasswordReader) -> Self {
        self.password_reader = password_reader;
        self
    }

    pub fn resolve_password(&self) -> Result<String, ImapProviderError> {
        self.password_cache
            .get_or_try_init(|| (self.password_reader)(&self.password_ref, &self.username))
            .cloned()
    }
}

impl std::fmt::Debug for ImapConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImapConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password_ref", &self.password_ref)
            .field("auth_required", &self.auth_required)
            .field("use_tls", &self.use_tls)
            .field("tls_mode", &self.tls_mode)
            .field("max_connections", &self.max_connections)
            .field("tls_cert_sha256", &self.tls_cert_sha256)
            .field("archive_folder", &self.archive_folder)
            .field("trash_folder", &self.trash_folder)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn deserialized_blank_folder_overrides_normalize_to_none() {
        for value in ["", "   "] {
            let config: ImapConfig = serde_json::from_value(serde_json::json!({
                "host": "imap.example.com",
                "port": 993,
                "username": "test",
                "password_ref": "test",
                "archive_folder": value,
                "trash_folder": value
            }))
            .unwrap();
            assert_eq!(config.archive_folder, None);
            assert_eq!(config.trash_folder, None);
        }

        let trimmed: ImapConfig = serde_json::from_value(serde_json::json!({
            "host": "imap.example.com",
            "port": 993,
            "username": "test",
            "password_ref": "test",
            "archive_folder": "  CustomArchive  ",
            "trash_folder": "  CustomBin  "
        }))
        .unwrap();
        assert_eq!(trimmed.archive_folder.as_deref(), Some("CustomArchive"));
        assert_eq!(trimmed.trash_folder.as_deref(), Some("CustomBin"));
    }

    #[test]
    fn rejects_empty_deserialized_certificate_pins() {
        for value in ["", "  "] {
            let config: ImapConfig = serde_json::from_value(serde_json::json!({
                "host": "imap.example.com", "port": 993,
                "username": "test", "password_ref": "test", "tls_cert_sha256": value
            }))
            .unwrap();
            assert!(
                config.pinned_fingerprint().is_err(),
                "an explicit malformed pin must not become system trust"
            );
        }
    }

    #[test]
    fn resolve_password_caches_first_lookup() {
        let lookup_count = Arc::new(AtomicUsize::new(0));
        let reader_count = lookup_count.clone();
        let config = ImapConfig::new(
            "imap.fastmail.com".into(),
            993,
            "user@fastmail.com".into(),
            "mxr/fastmail-imap".into(),
            true,
            true,
        )
        .with_password_reader(Arc::new(move |_, _| {
            reader_count.fetch_add(1, Ordering::SeqCst);
            Ok("app-password".to_string())
        }));

        assert_eq!(config.resolve_password().unwrap(), "app-password");
        assert_eq!(config.resolve_password().unwrap(), "app-password");
        assert_eq!(lookup_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failed_lookup_does_not_poison_cache() {
        let lookup_count = Arc::new(AtomicUsize::new(0));
        let reader_count = lookup_count.clone();
        let config = ImapConfig::new(
            "imap.fastmail.com".into(),
            993,
            "user@fastmail.com".into(),
            "mxr/fastmail-imap".into(),
            true,
            true,
        )
        .with_password_reader(Arc::new(move |_, _| {
            let attempt = reader_count.fetch_add(1, Ordering::SeqCst);
            if attempt == 0 {
                Err(ImapProviderError::Keyring("denied".to_string()))
            } else {
                Ok("app-password".to_string())
            }
        }));

        assert!(config.resolve_password().is_err());
        assert_eq!(config.resolve_password().unwrap(), "app-password");
        assert_eq!(config.resolve_password().unwrap(), "app-password");
        assert_eq!(lookup_count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn builder_methods_validate_pins_clamp_connections_normalize_folders_and_format_debug() {
        let valid_pin = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let default_config = ImapConfig::new(
            "imap.example.com".into(),
            993,
            "user@example.com".into(),
            "mxr/imap-ref".into(),
            true,
            true,
        );
        let keyring_err = default_config
            .resolve_password()
            .expect_err("default password reader must error");
        assert!(matches!(
            keyring_err,
            ImapProviderError::Keyring(msg) if msg.contains("mxr/imap-ref")
        ));

        let bad_pin_err = default_config
            .clone()
            .with_tls_cert_sha256(Some("bad-pin".into()))
            .expect_err("malformed pin must be rejected");
        assert!(matches!(bad_pin_err, ImapProviderError::Connection(_)));

        let configured = default_config
            .with_tls_mode(Some(TlsMode::Starttls))
            .with_tls_cert_sha256(Some(valid_pin.into()))
            .expect("valid pin")
            .with_password("inline-secret".into())
            .with_max_connections(0)
            .with_archive_folder(Some("  Archive  ".into()))
            .with_trash_folder(Some("   ".into()));

        assert_eq!(configured.tls_mode, Some(TlsMode::Starttls));
        assert_eq!(configured.max_connections, 1);
        assert_eq!(configured.archive_folder.as_deref(), Some("Archive"));
        assert_eq!(configured.trash_folder, None);
        assert_eq!(
            configured.resolve_password().expect("inline password"),
            "inline-secret"
        );
        let parsed_pin = configured
            .pinned_fingerprint()
            .expect("pin parses")
            .expect("pin present");
        assert_eq!(parsed_pin.to_string(), valid_pin);

        let debug = format!("{configured:?}");
        assert!(debug.contains("imap.example.com"));
        assert!(!debug.contains("inline-secret"));
    }
}

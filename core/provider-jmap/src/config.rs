//! Configuration and URL transport policy for the JMAP provider.

use mxr_core::MxrError;
use std::fmt;
use url::{Host, Url};

/// Connection settings for an RFC 8620 / RFC 8621 JMAP account.
#[derive(Clone, PartialEq, Eq)]
pub struct JmapConfig {
    /// JMAP session resource URL (typically `https://<host>/.well-known/jmap`).
    pub session_url: String,
    /// Username for HTTP Basic authentication when `bearer_token` is unset.
    pub username: String,
    /// Password or app password for HTTP Basic authentication.
    pub password: String,
    /// Optional OAuth/API bearer token; takes precedence over Basic auth when non-empty.
    pub bearer_token: Option<String>,
    /// Whether requests must attach credentials before hitting the server.
    pub auth_required: bool,
}

impl fmt::Debug for JmapConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JmapConfig")
            .field("session_url", &self.session_url)
            .field("username", &self.username)
            .field(
                "password",
                &if self.password.is_empty() {
                    ""
                } else {
                    "<redacted>"
                },
            )
            .field(
                "bearer_token",
                &self.bearer_token.as_ref().map(|_| "<redacted>"),
            )
            .field("auth_required", &self.auth_required)
            .finish()
    }
}

impl JmapConfig {
    /// Validate the session URL and credential configuration.
    pub fn validate(&self) -> Result<Url, MxrError> {
        let parsed = validate_jmap_url(&self.session_url)?;
        if self.auth_required && !self.has_credentials() {
            return Err(MxrError::ProviderAuth(
                "JMAP credentials are required when auth_required is true".to_string(),
            ));
        }
        Ok(parsed)
    }

    /// True when either a non-empty bearer token or Basic credentials are present.
    pub fn has_credentials(&self) -> bool {
        self.bearer_token
            .as_deref()
            .is_some_and(|token| !token.trim().is_empty())
            || !self.username.is_empty()
            || !self.password.is_empty()
    }
}

/// Returns true when `raw` parses as a URL pointing at a loopback host
/// (`127.0.0.1`, any `127.0.0.0/8` IPv4 loopback, `localhost`, or `[::1]`).
pub fn is_loopback_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    is_loopback_host(&parsed)
}

fn is_loopback_host(parsed: &Url) -> bool {
    match parsed.host() {
        Some(Host::Ipv4(v4)) => v4.is_loopback(),
        Some(Host::Ipv6(v6)) => v6.is_loopback(),
        Some(Host::Domain(domain)) => domain
            .trim_end_matches('.')
            .eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

/// Validate that a JMAP endpoint URL uses `https://`, or `http://` strictly
/// when targeting a loopback host.
pub fn validate_jmap_url(raw: &str) -> Result<Url, MxrError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MxrError::Provider(
            "JMAP session URL must not be empty".to_string(),
        ));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|err| MxrError::Provider(format!("Invalid JMAP URL '{trimmed}': {err}")))?;
    if parsed.host().is_none() {
        return Err(MxrError::Provider(format!(
            "JMAP URL '{trimmed}' is missing a host"
        )));
    }
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if is_loopback_host(&parsed) => Ok(parsed),
        "http" => Err(MxrError::Provider(
            "Remote JMAP endpoints must use https://; plaintext http:// is allowed only for loopback hosts (127.0.0.1, localhost, [::1])".to_string(),
        )),
        scheme => Err(MxrError::Provider(format!(
            "Unsupported JMAP URL scheme '{scheme}'; expected https or loopback http"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_detection_covers_ipv4_localhost_and_ipv6() {
        assert!(is_loopback_url("http://127.0.0.1:8080/.well-known/jmap"));
        assert!(is_loopback_url("http://localhost:8080/.well-known/jmap"));
        assert!(is_loopback_url("http://LOCALHOST/.well-known/jmap"));
        assert!(is_loopback_url("http://[::1]:8080/.well-known/jmap"));
        assert!(is_loopback_url("https://127.0.0.1/.well-known/jmap"));
        assert!(!is_loopback_url("http://api.fastmail.com/.well-known/jmap"));
        assert!(!is_loopback_url("http://192.168.1.10/.well-known/jmap"));
        assert!(!is_loopback_url("not-a-url"));
    }

    #[test]
    fn url_validation_allows_https_and_loopback_http_but_rejects_remote_http() {
        assert!(validate_jmap_url("https://api.fastmail.com/jmap/session").is_ok());
        assert!(validate_jmap_url("http://127.0.0.1:9000/.well-known/jmap").is_ok());
        assert!(validate_jmap_url("http://localhost:9000/.well-known/jmap").is_ok());
        assert!(validate_jmap_url("http://[::1]:9000/.well-known/jmap").is_ok());

        let remote_http = validate_jmap_url("http://api.fastmail.com/jmap/session").unwrap_err();
        assert!(matches!(remote_http, MxrError::Provider(_)));

        let remote_ip = validate_jmap_url("http://10.0.0.5/.well-known/jmap").unwrap_err();
        assert!(matches!(remote_ip, MxrError::Provider(_)));

        let bad_scheme = validate_jmap_url("ftp://127.0.0.1/.well-known/jmap").unwrap_err();
        assert!(matches!(bad_scheme, MxrError::Provider(_)));
    }

    #[test]
    fn config_requires_credentials_only_when_auth_required_is_true() {
        let no_auth = JmapConfig {
            session_url: "http://127.0.0.1:8080/.well-known/jmap".to_string(),
            username: String::new(),
            password: String::new(),
            bearer_token: None,
            auth_required: false,
        };
        assert!(no_auth.validate().is_ok());

        let auth_missing = JmapConfig {
            auth_required: true,
            ..no_auth
        };
        assert!(matches!(
            auth_missing.validate().unwrap_err(),
            MxrError::ProviderAuth(_)
        ));
    }
}

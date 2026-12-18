#![cfg_attr(
    test,
    expect(
        clippy::panic,
        reason = "tests panic with diagnostic context for direct failures"
    )
)]

use mxr_core::types::UnsubscribeMethod;
use reqwest::Client;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const LOOPBACK_CA_CERT_ENV: &str = "MXR_UNSUBSCRIBE_LOOPBACK_CA_CERT_PATH";

pub fn loopback_ca_cert_path() -> Option<PathBuf> {
    let value = std::env::var_os(LOOPBACK_CA_CERT_ENV)?;
    if value.is_empty() {
        return None;
    }
    Some(PathBuf::from(value))
}

/// Result of an unsubscribe attempt.
///
/// Failure text is written for the user and the logs. It never contains the
/// unsubscribe URL or an address: those carry recipient ids and tokens.
#[derive(Debug)]
pub enum UnsubscribeResult {
    Success(String),
    /// The sender's unsubscribe page was handed to the browser. The page may
    /// never load, and the sender may never act on it, so this is not a
    /// confirmed send: the caller releases its claim and reports the handoff.
    BrowserOpened,
    Failed(String),
    NoMethod,
}

#[cfg(test)]
tokio::task_local! {
    static ALLOW_TEST_LOOPBACK_ONE_CLICK: bool;
}

#[cfg(test)]
pub(crate) async fn with_test_loopback_one_click_allowed<F: std::future::Future>(
    fut: F,
) -> F::Output {
    ALLOW_TEST_LOOPBACK_ONE_CLICK.scope(true, fut).await
}

#[cfg(test)]
fn test_loopback_one_click_allowed() -> bool {
    ALLOW_TEST_LOOPBACK_ONE_CLICK
        .try_with(|allowed| *allowed)
        .unwrap_or(false)
}

#[cfg(test)]
tokio::task_local! {
    static TEST_BROWSER_OPENS: std::sync::Arc<std::sync::Mutex<Vec<String>>>;
}

#[cfg(test)]
pub(crate) async fn with_recorded_browser_opens<F: std::future::Future>(
    fut: F,
) -> (F::Output, Vec<String>) {
    let opens = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let output = TEST_BROWSER_OPENS.scope(opens.clone(), fut).await;
    let opened = opens
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    (output, opened)
}

/// The web page a link method unsubscribes through, checked like the host
/// checks a page before it opens it. `None` for methods that are not a page.
pub fn unsubscribe_page(method: &UnsubscribeMethod) -> Option<Result<String, &'static str>> {
    match method {
        UnsubscribeMethod::HttpLink { url } | UnsubscribeMethod::BodyLink { url } => {
            Some(validate_public_url(url, false).map(String::from))
        }
        _ => None,
    }
}

pub async fn execute_unsubscribe(method: &UnsubscribeMethod, client: &Client) -> UnsubscribeResult {
    match method {
        UnsubscribeMethod::OneClick { url } => {
            #[cfg(test)]
            if test_loopback_one_click_allowed() {
                return post_one_click(client, url).await;
            }
            let _ = client;
            execute_one_click(url).await
        }

        UnsubscribeMethod::HttpLink { url } | UnsubscribeMethod::BodyLink { url } => {
            let parsed = match validate_public_url(url, false) {
                Ok(parsed) => parsed,
                Err(reason) => return UnsubscribeResult::Failed(reason.to_string()),
            };
            match open_in_browser(parsed.as_str()) {
                Ok(()) => UnsubscribeResult::BrowserOpened,
                Err(_) => UnsubscribeResult::Failed(
                    "could not open the unsubscribe page in a browser".into(),
                ),
            }
        }

        UnsubscribeMethod::Mailto { address, .. } => {
            UnsubscribeResult::Success(format!("Send an email to {address} to unsubscribe."))
        }

        UnsubscribeMethod::None => UnsubscribeResult::NoMethod,
    }
}

fn validate_public_url(url: &str, require_https: bool) -> Result<url::Url, &'static str> {
    if url.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
        return Err("unsubscribe URL contains invalid control characters");
    }
    let parsed = url::Url::parse(url).map_err(|_| "invalid unsubscribe URL")?;
    let scheme_ok = if require_https {
        parsed.scheme() == "https"
    } else {
        matches!(parsed.scheme(), "https" | "http")
    };
    if !scheme_ok {
        return Err(if require_https {
            "one-click unsubscribe requires an https URL"
        } else {
            "unsubscribe link must use http or https"
        });
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("unsubscribe URL must not include credentials");
    }
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) => {
            if !mxr_reading::fetch::is_public_ip(IpAddr::V4(ip)) {
                return Err("unsubscribe target is on a private or local network");
            }
        }
        Some(url::Host::Ipv6(ip)) => {
            if !mxr_reading::fetch::is_public_ip(IpAddr::V6(ip)) {
                return Err("unsubscribe target is on a private or local network");
            }
        }
        Some(url::Host::Domain(domain)) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
            {
                return Err("unsubscribe target is on a private or local network");
            }
            if let Ok(ip) = lower.parse::<IpAddr>() {
                if !mxr_reading::fetch::is_public_ip(ip) {
                    return Err("unsubscribe target is on a private or local network");
                }
            }
        }
        None => return Err("unsubscribe URL is missing a host"),
    }
    Ok(parsed)
}

async fn execute_one_click(url: &str) -> UnsubscribeResult {
    let parsed = match validate_public_url(url, true) {
        Ok(parsed) => parsed,
        Err(reason) => return UnsubscribeResult::Failed(reason.to_string()),
    };
    let Some(host) = parsed.host_str() else {
        return UnsubscribeResult::Failed("unsubscribe URL is missing a host".into());
    };
    let Some(port) = parsed.port_or_known_default() else {
        return UnsubscribeResult::Failed("unsubscribe URL has an invalid port".into());
    };
    let addrs: Vec<SocketAddr> = match parsed.host() {
        Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(IpAddr::V4(ip), port)],
        Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(IpAddr::V6(ip), port)],
        Some(url::Host::Domain(domain)) => match tokio::net::lookup_host((domain, port)).await {
            Ok(resolved) => resolved.collect(),
            Err(_) => {
                return UnsubscribeResult::Failed(
                    "could not resolve the sender's unsubscribe host".into(),
                );
            }
        },
        None => return UnsubscribeResult::Failed("unsubscribe URL is missing a host".into()),
    };
    if addrs.is_empty() {
        return UnsubscribeResult::Failed("could not resolve the sender's unsubscribe host".into());
    }
    if addrs
        .iter()
        .any(|addr| !mxr_reading::fetch::is_public_ip(addr.ip()))
    {
        return UnsubscribeResult::Failed(
            "refused one-click unsubscribe target on a private or local network".into(),
        );
    }
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15));
    if matches!(parsed.host(), Some(url::Host::Domain(_))) {
        builder = builder.resolve_to_addrs(host, &addrs);
    }
    let hardened = match builder.build() {
        Ok(client) => client,
        Err(_) => {
            return UnsubscribeResult::Failed(
                "could not build the HTTP client for unsubscribe".into(),
            );
        }
    };
    post_one_click(&hardened, parsed.as_str()).await
}

fn validate_loopback_url(url: &str) -> Result<url::Url, &'static str> {
    if url.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
        return Err("unsubscribe URL contains invalid control characters");
    }
    let parsed = url::Url::parse(url).map_err(|_| "invalid unsubscribe URL")?;
    if parsed.scheme() != "https" {
        return Err("one-click unsubscribe requires an https URL");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("unsubscribe URL must not include credentials");
    }
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) if ip.is_loopback() => Ok(parsed),
        Some(url::Host::Ipv6(ip)) if ip.is_loopback() => Ok(parsed),
        Some(url::Host::Domain(domain))
            if domain
                .trim_end_matches('.')
                .eq_ignore_ascii_case("localhost") =>
        {
            Ok(parsed)
        }
        Some(_) => Err("loopback one-click unsubscribe target must be loopback"),
        None => Err("unsubscribe URL is missing a host"),
    }
}

pub async fn execute_loopback_one_click(url: &str, ca_path: &Path) -> UnsubscribeResult {
    let parsed = match validate_loopback_url(url) {
        Ok(parsed) => parsed,
        Err(reason) => return UnsubscribeResult::Failed(reason.to_string()),
    };
    let Some(host) = parsed.host_str() else {
        return UnsubscribeResult::Failed("unsubscribe URL is missing a host".into());
    };
    let Some(port) = parsed.port_or_known_default() else {
        return UnsubscribeResult::Failed("unsubscribe URL has an invalid port".into());
    };
    let addrs: Vec<SocketAddr> = match parsed.host() {
        Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(IpAddr::V4(ip), port)],
        Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(IpAddr::V6(ip), port)],
        Some(url::Host::Domain(domain)) => match tokio::net::lookup_host((domain, port)).await {
            Ok(resolved) => resolved.collect(),
            Err(_) => {
                return UnsubscribeResult::Failed(
                    "could not resolve the sender's unsubscribe host".into(),
                );
            }
        },
        None => return UnsubscribeResult::Failed("unsubscribe URL is missing a host".into()),
    };
    if addrs.is_empty() {
        return UnsubscribeResult::Failed("could not resolve the sender's unsubscribe host".into());
    }
    if addrs.iter().any(|addr| !addr.ip().is_loopback()) {
        return UnsubscribeResult::Failed(
            "refused loopback one-click unsubscribe target outside loopback".into(),
        );
    }
    let pem_bytes = match tokio::fs::read(ca_path).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return UnsubscribeResult::Failed(
                "could not read loopback unsubscribe CA certificate".into(),
            );
        }
    };
    let ca_cert = match reqwest::Certificate::from_pem(&pem_bytes) {
        Ok(cert) => cert,
        Err(_) => {
            return UnsubscribeResult::Failed("invalid loopback unsubscribe CA certificate".into());
        }
    };
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .tls_certs_only([ca_cert]);
    if matches!(parsed.host(), Some(url::Host::Domain(_))) {
        builder = builder.resolve_to_addrs(host, &addrs);
    }
    let hardened = match builder.build() {
        Ok(client) => client,
        Err(_) => {
            return UnsubscribeResult::Failed(
                "could not build the HTTP client for unsubscribe".into(),
            );
        }
    };
    post_one_click(&hardened, parsed.as_str()).await
}

async fn post_one_click(client: &Client, url: &str) -> UnsubscribeResult {
    match client
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body("List-Unsubscribe=One-Click")
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            UnsubscribeResult::Success("Unsubscribed via one-click.".into())
        }
        Ok(resp) => {
            UnsubscribeResult::Failed(format!("the sender's server answered {}", resp.status()))
        }
        Err(error) => UnsubscribeResult::Failed(format!(
            "could not complete the request to the sender's server ({})",
            request_failure_kind(&error)
        )),
    }
}

#[cfg(test)]
async fn post_one_click_with_client(url: &str, client: &Client) -> UnsubscribeResult {
    post_one_click(client, url).await
}

/// The kind of a failed request, without the error's text. reqwest's Display
/// includes the full URL.
fn request_failure_kind(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "could not connect"
    } else if error.is_builder() {
        "invalid request"
    } else {
        "request failed"
    }
}

fn open_in_browser(url: &str) -> Result<(), std::io::Error> {
    #[cfg(test)]
    if TEST_BROWSER_OPENS
        .try_with(|opens| {
            opens
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(url.to_owned());
        })
        .is_ok()
    {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "linux")]
    let cmd = "xdg-open";
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let cmd = "open";

    std::process::Command::new(cmd).arg(url).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_click(url: String) -> UnsubscribeMethod {
        UnsubscribeMethod::OneClick { url }
    }

    #[tokio::test]
    async fn failures_never_name_the_url() {
        let url = "http://127.0.0.1:1/unsubscribe?recipient=secret-token-123";
        let result = execute_unsubscribe(&one_click(url.into()), &Client::new()).await;
        let UnsubscribeResult::Failed(message) = result else {
            panic!("expected a failure, got {result:?}");
        };
        assert!(!message.contains("secret-token-123"), "{message}");
        assert!(!message.contains("127.0.0.1"), "{message}");

        let transport_result = post_one_click_with_client(url, &Client::new()).await;
        let UnsubscribeResult::Failed(transport_message) = transport_result else {
            panic!("expected a failure, got {transport_result:?}");
        };
        assert!(
            !transport_message.contains("secret-token-123"),
            "{transport_message}"
        );
        assert!(
            !transport_message.contains("127.0.0.1"),
            "{transport_message}"
        );
        assert!(
            transport_message.contains("could not connect"),
            "{transport_message}"
        );
    }

    #[tokio::test]
    async fn execute_unsubscribe_rejects_unsafe_schemes_and_private_targets() {
        let client = Client::new();
        for url in [
            "http://example.com/unsubscribe",
            "https://127.0.0.1/unsubscribe",
            "https://[fec0::1]/unsubscribe",
            "https://169.254.169.254/latest/meta-data",
            "https://localhost/unsubscribe",
            "https://service.local/unsubscribe",
            "https://meta.internal/unsubscribe",
            "https://user:pass@example.com/unsubscribe",
            "javascript:alert(1)",
        ] {
            let result = execute_unsubscribe(&one_click(url.into()), &client).await;
            assert!(
                matches!(result, UnsubscribeResult::Failed(_)),
                "expected OneClick {url} to fail, got {result:?}"
            );
        }

        for url in [
            "http://127.0.0.1/unsubscribe",
            "https://169.254.169.254/latest/meta-data",
            "https://localhost/unsubscribe",
            "https://printer.local/unsubscribe",
            "https://metadata.internal/unsubscribe",
            "https://user:pass@example.com/unsubscribe",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            let http_result =
                execute_unsubscribe(&UnsubscribeMethod::HttpLink { url: url.into() }, &client)
                    .await;
            assert!(
                matches!(http_result, UnsubscribeResult::Failed(_)),
                "expected HttpLink {url} to fail, got {http_result:?}"
            );

            let body_result =
                execute_unsubscribe(&UnsubscribeMethod::BodyLink { url: url.into() }, &client)
                    .await;
            assert!(
                matches!(body_result, UnsubscribeResult::Failed(_)),
                "expected BodyLink {url} to fail, got {body_result:?}"
            );
        }
    }

    #[tokio::test]
    async fn one_click_posts_rfc_8058_form_body() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::header(
                "content-type",
                "application/x-www-form-urlencoded",
            ))
            .and(wiremock::matchers::body_string(
                "List-Unsubscribe=One-Click",
            ))
            .respond_with(wiremock::ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        let client = Client::new();
        let result =
            post_one_click_with_client(&format!("{}/unsubscribe", server.uri()), &client).await;

        assert!(
            matches!(result, UnsubscribeResult::Success(_)),
            "Expected successful one-click unsubscribe, got: {result:?}"
        );
        server.verify().await;
    }

    #[tokio::test]
    async fn execute_loopback_one_click_rejects_non_https_and_non_loopback_targets() {
        let ca_path = Path::new("/nonexistent/loopback-ca.pem");
        for url in [
            "http://127.0.0.1/unsubscribe",
            "https://169.254.169.254/latest/meta-data",
            "https://10.0.0.1/unsubscribe",
            "https://user:pass@127.0.0.1/unsubscribe",
            "https://example.com/unsubscribe",
        ] {
            let result = execute_loopback_one_click(url, ca_path).await;
            assert!(
                matches!(result, UnsubscribeResult::Failed(_)),
                "expected loopback one-click {url} to fail, got {result:?}"
            );
        }
    }
}

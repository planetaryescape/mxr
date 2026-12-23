//! HTTP/JSON client and session discovery for RFC 8620 / RFC 8621 JMAP.

use crate::config::{is_loopback_url, validate_jmap_url, JmapConfig};
use base64::Engine as _;
use mxr_core::MxrError;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER};
use reqwest::StatusCode;
use serde_json::{json, Value};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::RwLock;

/// RFC 8620 core capability URN.
pub const JMAP_CORE: &str = "urn:ietf:params:jmap:core";
/// RFC 8621 mail capability URN.
pub const JMAP_MAIL: &str = "urn:ietf:params:jmap:mail";
/// RFC 8621 email submission capability URN.
pub const JMAP_SUBMISSION: &str = "urn:ietf:params:jmap:submission";

const JMAP_HTTP_TIMEOUT: Duration = Duration::from_secs(60);
const JMAP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Discovered RFC 8620 JMAP session metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapSession {
    pub api_url: String,
    pub upload_url: Option<String>,
    pub download_url: Option<String>,
    pub mail_account_id: String,
    pub submission_account_id: String,
    pub capabilities: Vec<String>,
}

/// Method-level JMAP error returned as `["error", {"type": ..., "description": ...}, call_id]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapMethodError {
    pub error_type: String,
    pub description: String,
}

/// Errors produced by the JMAP transport and protocol layer.
#[derive(Debug, Error)]
pub enum JmapError {
    #[error("Invalid JMAP configuration: {0}")]
    Config(String),
    #[error("JMAP authentication failed: {0}")]
    Auth(String),
    #[error("JMAP rate limited (retry after {retry_after_secs}s): {detail}")]
    RateLimited {
        retry_after_secs: u64,
        detail: String,
    },
    #[error("JMAP HTTP status {status}: {body}")]
    HttpStatus { status: u16, body: String },
    #[error("JMAP transport error: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("JMAP protocol error: {0}")]
    Protocol(String),
    #[error("JMAP method error ({error_type}): {description}")]
    MethodError {
        error_type: String,
        description: String,
    },
}

impl From<JmapError> for MxrError {
    fn from(err: JmapError) -> Self {
        match err {
            JmapError::Auth(msg) => Self::ProviderAuth(msg),
            JmapError::RateLimited {
                retry_after_secs,
                detail,
            } => Self::RateLimited {
                retry_after_secs,
                detail: Some(detail),
            },
            JmapError::MethodError {
                ref error_type,
                ref description,
            } if error_type == "cannotCalculateChanges" => Self::SyncCursorExpired {
                reason: if description.is_empty() {
                    "JMAP server returned cannotCalculateChanges".to_string()
                } else {
                    format!("JMAP server returned cannotCalculateChanges: {description}")
                },
            },
            other => Self::Provider(other.to_string()),
        }
    }
}

/// Async JMAP HTTP client with cached session discovery.
pub struct JmapClient {
    config: JmapConfig,
    http: reqwest::Client,
    session: RwLock<Option<JmapSession>>,
}

impl JmapClient {
    /// Construct a validated JMAP client. Configures `.no_proxy()` when the
    /// session URL points at a loopback host.
    pub fn new(config: JmapConfig) -> Result<Self, MxrError> {
        config.validate()?;
        let mut builder = reqwest::Client::builder()
            .timeout(JMAP_HTTP_TIMEOUT)
            .connect_timeout(JMAP_CONNECT_TIMEOUT);
        if is_loopback_url(&config.session_url) {
            builder = builder.no_proxy();
        }
        let http = builder.build().map_err(|err| {
            MxrError::Provider(format!("Failed to build JMAP HTTP client: {err}"))
        })?;
        Ok(Self {
            config,
            http,
            session: RwLock::new(None),
        })
    }

    /// Borrow the immutable configuration.
    pub fn config(&self) -> &JmapConfig {
        &self.config
    }

    /// Return the currently cached session without contacting the server.
    pub async fn cached_session(&self) -> Option<JmapSession> {
        self.session.read().await.clone()
    }

    /// Drop any cached session so the next call re-discovers it.
    pub async fn clear_session(&self) {
        *self.session.write().await = None;
    }

    /// Fetch the RFC 8620 Session object via `GET <session_url>` and cache it.
    pub async fn discover_session(&self) -> Result<JmapSession, JmapError> {
        let request = self
            .http
            .get(&self.config.session_url)
            .header(ACCEPT, "application/json");
        let request = self.apply_auth(request)?;
        let response = request.send().await?;
        let body = read_checked_json(response, "session discovery").await?;
        let session = parse_session(&body)?;
        *self.session.write().await = Some(session.clone());
        Ok(session)
    }

    /// Return the cached session, running [`Self::discover_session`] lazily if absent.
    pub async fn ensure_session(&self) -> Result<JmapSession, JmapError> {
        let cached = self.session.read().await.clone();
        if let Some(session) = cached {
            return Ok(session);
        }
        self.discover_session().await
    }

    /// Execute one RFC 8620 batched JMAP API request (`POST <apiUrl>`) and
    /// return the decoded `(method_name, arguments, call_id)` tuples.
    pub async fn call(
        &self,
        using: &[&str],
        method_calls: Vec<Value>,
    ) -> Result<Vec<(String, Value, String)>, JmapError> {
        let session = self.ensure_session().await?;
        let payload = json!({
            "using": using,
            "methodCalls": method_calls,
        });
        let request = self
            .http
            .post(&session.api_url)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .json(&payload);
        let request = self.apply_auth(request)?;
        let response = request.send().await?;
        let body = read_checked_json(response, "JMAP API call").await?;
        parse_method_responses(&body)
    }

    /// Download raw blob bytes using the session's RFC 8620 `downloadUrl` template.
    pub async fn download_blob(
        &self,
        blob_id: &str,
        name: &str,
        content_type: &str,
    ) -> Result<Vec<u8>, JmapError> {
        let session = self.ensure_session().await?;
        let template = session.download_url.as_deref().ok_or_else(|| {
            JmapError::Protocol("JMAP session does not advertise downloadUrl".to_string())
        })?;
        let url = expand_download_url(
            template,
            &session.mail_account_id,
            blob_id,
            name,
            content_type,
        )?;
        let request = self.http.get(&url);
        let request = self.apply_auth(request)?;
        let response = request.send().await?;
        let status = response.status();
        if !status.is_success() {
            return Err(classify_http_error(response, "blob download").await);
        }
        let bytes = response.bytes().await?;
        Ok(bytes.to_vec())
    }

    /// Verify connectivity and credentials by discovering the session and
    /// invoking `Mailbox/get`.
    pub async fn test_connection(&self) -> Result<JmapSession, MxrError> {
        let session = self.discover_session().await.map_err(MxrError::from)?;
        let responses = self
            .call(
                &[JMAP_CORE, JMAP_MAIL],
                vec![json!([
                    "Mailbox/get",
                    { "accountId": session.mail_account_id },
                    "m0"
                ])],
            )
            .await
            .map_err(MxrError::from)?;
        let first = responses.first().ok_or_else(|| {
            MxrError::Provider(
                "JMAP server returned empty methodResponses for Mailbox/get".to_string(),
            )
        })?;
        if let Some(err) = extract_method_error(first) {
            return Err(MxrError::from(JmapError::MethodError {
                error_type: err.error_type,
                description: err.description,
            }));
        }
        Ok(session)
    }

    fn apply_auth(
        &self,
        builder: reqwest::RequestBuilder,
    ) -> Result<reqwest::RequestBuilder, JmapError> {
        if let Some(token) = self
            .config
            .bearer_token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty())
        {
            return Ok(builder.header(AUTHORIZATION, format!("Bearer {token}")));
        }
        if !self.config.username.is_empty() || !self.config.password.is_empty() {
            let encoded = base64::engine::general_purpose::STANDARD
                .encode(format!("{}:{}", self.config.username, self.config.password));
            return Ok(builder.header(AUTHORIZATION, format!("Basic {encoded}")));
        }
        if self.config.auth_required {
            return Err(JmapError::Auth("JMAP credentials are required".to_string()));
        }
        Ok(builder)
    }
}

/// Inspect a single decoded JMAP method response tuple and return its method
/// error payload when the method name is `"error"`.
pub fn extract_method_error(response: &(String, Value, String)) -> Option<JmapMethodError> {
    if response.0 != "error" {
        return None;
    }
    let error_type = response
        .1
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let description = response
        .1
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(JmapMethodError {
        error_type,
        description,
    })
}

/// True when `response` is an RFC 8620 `["error", {"type": "cannotCalculateChanges"}, _]` tuple.
pub fn is_cannot_calculate_changes(response: &(String, Value, String)) -> bool {
    extract_method_error(response).is_some_and(|err| err.error_type == "cannotCalculateChanges")
}

async fn read_checked_json(response: reqwest::Response, context: &str) -> Result<Value, JmapError> {
    if !response.status().is_success() {
        return Err(classify_http_error(response, context).await);
    }
    let text = response.text().await?;
    serde_json::from_str(&text)
        .map_err(|err| JmapError::Protocol(format!("Invalid JSON in {context}: {err}")))
}

async fn classify_http_error(response: reqwest::Response, context: &str) -> JmapError {
    let status = response.status();
    let retry_after_secs = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .unwrap_or(60);
    let body = response.text().await.unwrap_or_default();
    let detail = truncate_error_body(&body);
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            JmapError::Auth(format!("{context} rejected ({status}): {detail}"))
        }
        StatusCode::TOO_MANY_REQUESTS => JmapError::RateLimited {
            retry_after_secs,
            detail: format!("JMAP {context}: {detail}"),
        },
        _ => JmapError::HttpStatus {
            status: status.as_u16(),
            body: detail,
        },
    }
}

fn truncate_error_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return "empty response body".to_string();
    }
    let mut out = trimmed.to_string();
    mxr_core::text::truncate_to_char_boundary(&mut out, 512);
    out
}

fn parse_session(value: &Value) -> Result<JmapSession, JmapError> {
    let api_url = value
        .get("apiUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .ok_or_else(|| JmapError::Protocol("JMAP session missing apiUrl".to_string()))?
        .to_string();
    validate_jmap_url(&api_url).map_err(|err| JmapError::Config(err.to_string()))?;

    let upload_url = value
        .get("uploadUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string);
    let download_url = value
        .get("downloadUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string);

    let mut capabilities: Vec<String> = value
        .get("capabilities")
        .and_then(Value::as_object)
        .map_or_else(Vec::new, |map| map.keys().cloned().collect());
    capabilities.sort();

    let primary = value.get("primaryAccounts").and_then(Value::as_object);
    let accounts = value.get("accounts").and_then(Value::as_object);

    let mail_account_id = primary
        .and_then(|map| map.get(JMAP_MAIL))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| find_account_with_capability(accounts, JMAP_MAIL))
        .or_else(|| accounts.and_then(|map| map.keys().next().cloned()))
        .ok_or_else(|| {
            JmapError::Protocol(
                "JMAP session does not expose a mail account in primaryAccounts or accounts"
                    .to_string(),
            )
        })?;

    let submission_account_id = primary
        .and_then(|map| map.get(JMAP_SUBMISSION))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| find_account_with_capability(accounts, JMAP_SUBMISSION))
        .unwrap_or_else(|| mail_account_id.clone());

    Ok(JmapSession {
        api_url,
        upload_url,
        download_url,
        mail_account_id,
        submission_account_id,
        capabilities,
    })
}

fn find_account_with_capability(
    accounts: Option<&serde_json::Map<String, Value>>,
    capability: &str,
) -> Option<String> {
    let map = accounts?;
    map.iter()
        .find(|(_, info)| {
            info.get("accountCapabilities")
                .and_then(Value::as_object)
                .is_some_and(|caps| caps.contains_key(capability))
        })
        .map(|(id, _)| id.clone())
}

fn parse_method_responses(body: &Value) -> Result<Vec<(String, Value, String)>, JmapError> {
    let list = body
        .get("methodResponses")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            JmapError::Protocol("JMAP response missing methodResponses array".to_string())
        })?;
    let mut parsed = Vec::with_capacity(list.len());
    for entry in list {
        let arr = entry.as_array().ok_or_else(|| {
            JmapError::Protocol("JMAP methodResponses entry is not an array".to_string())
        })?;
        if arr.len() < 3 {
            return Err(JmapError::Protocol(
                "JMAP methodResponses tuple must have 3 elements".to_string(),
            ));
        }
        let name = arr[0]
            .as_str()
            .ok_or_else(|| {
                JmapError::Protocol("JMAP method response name is not a string".to_string())
            })?
            .to_string();
        let args = arr[1].clone();
        let call_id = arr[2]
            .as_str()
            .ok_or_else(|| {
                JmapError::Protocol("JMAP method response callId is not a string".to_string())
            })?
            .to_string();
        parsed.push((name, args, call_id));
    }
    Ok(parsed)
}

fn expand_download_url(
    template: &str,
    account_id: &str,
    blob_id: &str,
    name: &str,
    content_type: &str,
) -> Result<String, JmapError> {
    let expanded = template
        .replace("{accountId}", &percent_encode_component(account_id))
        .replace("{blobId}", &percent_encode_component(blob_id))
        .replace("{name}", &percent_encode_component(name))
        .replace("{type}", &percent_encode_component(content_type));
    validate_jmap_url(&expanded).map_err(|err| JmapError::Config(err.to_string()))?;
    Ok(expanded)
}

fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_error_inspection_detects_cannot_calculate_changes() {
        let expired = (
            "error".to_string(),
            json!({
                "type": "cannotCalculateChanges",
                "description": "state expired"
            }),
            "c0".to_string(),
        );
        assert!(is_cannot_calculate_changes(&expired));
        let err = extract_method_error(&expired).unwrap();
        assert_eq!(err.error_type, "cannotCalculateChanges");
        assert_eq!(err.description, "state expired");

        let ok_resp = ("Email/changes".to_string(), json!({}), "c0".to_string());
        assert!(!is_cannot_calculate_changes(&ok_resp));
        assert!(extract_method_error(&ok_resp).is_none());
    }

    #[test]
    fn download_url_template_escapes_special_characters() {
        let url = expand_download_url(
            "https://mail.example.com/download/{accountId}/{blobId}/{name}?accept={type}",
            "acc-1",
            "blob/1?x=2",
            "report 1.pdf",
            "application/pdf",
        )
        .unwrap();
        assert_eq!(
            url,
            "https://mail.example.com/download/acc-1/blob%2F1%3Fx%3D2/report%201.pdf?accept=application%2Fpdf"
        );
    }
}

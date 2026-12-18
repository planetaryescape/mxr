use super::*;
use mxr_protocol::IpcErrorKind;

#[derive(Debug, thiserror::Error)]
pub(super) enum BridgeError {
    /// The daemon socket could not be reached at all.
    #[error("failed to connect to mxr daemon at {0}")]
    Connect(String),
    /// Transport failure after connecting: closed socket, io error, bad frame.
    #[error("ipc error: {0}")]
    Ipc(String),
    /// The daemon did not answer within the IPC deadline.
    #[error("ipc error: {0}")]
    Timeout(String),
    /// The daemon answered with an error. `kind` is the daemon's own failure
    /// class, so the HTTP status follows it instead of blaming the gateway.
    #[error("{message}")]
    Daemon { message: String, kind: IpcErrorKind },
    #[error("Global sync requires daemon IPC protocol {required}; running daemon uses {actual}. Update or restart mxr before retrying.")]
    UnsupportedProtocol { required: u32, actual: u32 },
    #[error("{message}")]
    ArchiveConflict {
        message: String,
        code: String,
        kind: IpcErrorKind,
        details: Option<serde_json::Value>,
    },
    #[error("{message}")]
    DraftConflict {
        message: String,
        details: Option<serde_json::Value>,
    },
    #[error("{source}")]
    ComposeRecovery {
        source: Box<Self>,
        accepted_draft: Option<AcceptedComposeDraft>,
        recovery_session: Option<RecoveredComposeSession>,
    },
    /// The HTTP request itself is malformed (bad id, unknown enum value,
    /// missing lens parameter). Never reaches the daemon.
    #[error("{0}")]
    BadRequest(String),
    /// The compose file the caller wrote does not parse or fails draft
    /// validation (no recipients, bad From, broken frontmatter). The user
    /// has to fix the draft; retrying cannot help, and the daemon is fine.
    #[error("{0}")]
    InvalidDraft(String),
    #[error("{message}")]
    Forbidden {
        message: String,
        code: String,
        details: Option<serde_json::Value>,
    },
    /// A device-management target is gone, expired or locked.
    #[error("{message}")]
    RemoteTarget {
        status: StatusCode,
        message: String,
        code: String,
    },
    #[error("unauthorized")]
    Unauthorized,
    #[error("unexpected response from daemon")]
    UnexpectedResponse,
}

impl BridgeError {
    pub(super) fn with_compose_evidence(
        self,
        accepted: Option<&Draft>,
        recovery_session: Option<RecoveredComposeSession>,
    ) -> Self {
        let accepted_draft = accepted.and_then(|draft| {
            draft.revision.map(|revision| AcceptedComposeDraft {
                draft_id: draft.id.clone(),
                revision,
            })
        });
        Self::ComposeRecovery {
            source: Box::new(self),
            accepted_draft,
            recovery_session,
        }
    }

    fn response_body(&self) -> serde_json::Value {
        if let Self::ComposeRecovery {
            source,
            accepted_draft,
            recovery_session,
        } = self
        {
            let mut body = source.response_body();
            if let Some(accepted) = accepted_draft {
                body["accepted_draft"] = json!(accepted);
            }
            if let Some(recovery) = recovery_session {
                body["recovery_session"] = json!(recovery);
                body["error"] = json!(format!(
                    "{source}. Your unsent edits remain at {}",
                    recovery.draft_path
                ));
            }
            return body;
        }
        json!({
            "error": self.to_string(),
            "code": self.code(),
            "details": match self {
                Self::DraftConflict { details, .. }
                | Self::ArchiveConflict { details, .. }
                | Self::Forbidden { details, .. } => details.clone(),
                Self::UnsupportedProtocol { required, actual } => Some(json!({
                    "required_protocol": required,
                    "actual_protocol": actual,
                })),
                _ => None,
            }
        })
    }

    pub(super) fn status(&self) -> StatusCode {
        match self {
            Self::ComposeRecovery { source, .. } => source.status(),
            Self::DraftConflict { .. } => StatusCode::CONFLICT,
            Self::UnsupportedProtocol { .. } => StatusCode::UPGRADE_REQUIRED,
            Self::ArchiveConflict { kind, .. } => {
                if matches!(kind, IpcErrorKind::Store | IpcErrorKind::Internal) {
                    StatusCode::INTERNAL_SERVER_ERROR
                } else {
                    StatusCode::CONFLICT
                }
            }
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden { .. } => StatusCode::FORBIDDEN,
            Self::RemoteTarget { status, .. } => *status,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::InvalidDraft(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Connect(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Timeout(_) => StatusCode::GATEWAY_TIMEOUT,
            Self::Ipc(_) | Self::UnexpectedResponse => StatusCode::BAD_GATEWAY,
            Self::Daemon { kind, .. } => match kind {
                IpcErrorKind::InvalidRequest | IpcErrorKind::Policy | IpcErrorKind::Unsupported => {
                    StatusCode::UNPROCESSABLE_ENTITY
                }
                IpcErrorKind::NotFound => StatusCode::NOT_FOUND,
                IpcErrorKind::RateLimited => StatusCode::TOO_MANY_REQUESTS,
                IpcErrorKind::Auth | IpcErrorKind::Provider => StatusCode::BAD_GATEWAY,
                IpcErrorKind::Store | IpcErrorKind::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            },
        }
    }

    /// Machine-readable companion to `error`: the daemon's `IpcErrorKind`
    /// code for daemon errors, otherwise the bridge failure class.
    pub(super) fn code(&self) -> &str {
        match self {
            Self::ComposeRecovery { source, .. } => source.code(),
            Self::ArchiveConflict { code, .. }
            | Self::Forbidden { code, .. }
            | Self::RemoteTarget { code, .. } => code,
            Self::DraftConflict { .. } => "draft_revision_conflict",
            Self::UnsupportedProtocol { .. } => "protocol_mismatch",
            Self::Daemon { kind, .. } => kind.as_code(),
            Self::InvalidDraft(_) => IpcErrorKind::InvalidRequest.as_code(),
            other => bridge_error_kind(other),
        }
    }
}

impl IntoResponse for BridgeError {
    fn into_response(self) -> Response {
        (self.status(), Json(self.response_body())).into_response()
    }
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct AuthQuery {
    #[serde(default)]
    pub(super) expected_revision: Option<i64>,
    #[serde(default)]
    pub(super) token: Option<String>,
}

/// Resolve the bridge token from request headers.
///
/// 1. `Authorization: Bearer <token>` — preferred, what generated SDKs use
/// 2. `Sec-WebSocket-Protocol: bearer, <token>` — browser WebSocket clients
///    (browsers cannot set `Authorization` on WS upgrades)
/// 3. `x-mxr-bridge-token: <token>` — v0.4.x compat, kept for the v0.5
///    cycle while older local clients migrate
pub(crate) fn extract_token(headers: &HeaderMap) -> Option<&str> {
    if let Some(value) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
    {
        return Some(value);
    }
    if let Some(value) = headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
    {
        // browsers join multiple subprotocols with `, ` — e.g.
        // `bearer, abc123`. The token is the trailing item after the
        // `bearer` marker.
        let mut parts = value.split(',').map(str::trim);
        if parts.clone().any(|p| p == "bearer") {
            if let Some(candidate) = parts.find(|p| !p.is_empty() && *p != "bearer") {
                return Some(candidate);
            }
        }
    }
    headers
        .get("x-mxr-bridge-token")
        .and_then(|value| value.to_str().ok())
}

/// Constant-time bearer-token check — the ONE place the bridge compares a
/// presented token to the expected one. `presented == None` is a fast false (no
/// secret is involved); a present token is compared to `expected` without an
/// early return, so a same-length wrong guess can't be distinguished from a
/// right one by timing (length, which is not secret here, is still revealed).
/// Mirrors the daemon IPC gate's constant-time comparison.
pub(crate) fn token_matches(presented: Option<&str>, expected: &str) -> bool {
    presented.is_some_and(|token| {
        constant_time_eq::constant_time_eq(token.as_bytes(), expected.as_bytes())
    })
}

pub(super) fn ensure_authorized(
    headers: &HeaderMap,
    _query_token: Option<&str>,
    expected_token: &str,
) -> Result<(), BridgeError> {
    if token_matches(extract_token(headers), expected_token) {
        return Ok(());
    }
    Err(BridgeError::Unauthorized)
}

pub(super) fn ensure_authorized_with_query_token(
    headers: &HeaderMap,
    query_token: Option<&str>,
    expected_token: &str,
) -> Result<(), BridgeError> {
    if token_matches(extract_token(headers).or(query_token), expected_token) {
        return Ok(());
    }
    Err(BridgeError::Unauthorized)
}

pub(super) fn next_bridge_request_id() -> u64 {
    NEXT_BRIDGE_REQUEST_ID.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn bridge_request_id(headers: &HeaderMap) -> u64 {
    headers
        .get("x-mxr-request-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or_else(next_bridge_request_id)
}

pub(super) fn bridge_error_kind(error: &BridgeError) -> &'static str {
    match error {
        BridgeError::ComposeRecovery { source, .. } => bridge_error_kind(source),
        BridgeError::Connect(_) => "connect",
        BridgeError::Ipc(_) => "ipc",
        BridgeError::Timeout(_) => "timeout",
        BridgeError::ArchiveConflict { .. } => "archive_conflict",
        BridgeError::DraftConflict { .. } => "draft_revision_conflict",
        BridgeError::Daemon { .. } => "daemon",
        BridgeError::UnsupportedProtocol { .. } => "protocol_mismatch",
        BridgeError::BadRequest(_) => "bad_request",
        BridgeError::InvalidDraft(_) => "invalid_draft",
        BridgeError::Forbidden { .. } => "forbidden",
        BridgeError::RemoteTarget { .. } => "remote_target",
        BridgeError::Unauthorized => "unauthorized",
        BridgeError::UnexpectedResponse => "unexpected_response",
    }
}

pub(super) fn bridge_error_is_missing_file(error: &BridgeError) -> bool {
    matches!(
        error,
        BridgeError::Ipc(message) if message.contains("No such file or directory (os error 2)")
    )
}

pub(super) fn account_sync_kind(account: &mxr_protocol::AccountConfigData) -> &'static str {
    match account.sync {
        Some(mxr_protocol::AccountSyncConfigData::Gmail { .. }) => "gmail",
        Some(mxr_protocol::AccountSyncConfigData::Imap { .. }) => "imap",
        Some(mxr_protocol::AccountSyncConfigData::OutlookPersonal { .. }) => "outlook",
        Some(mxr_protocol::AccountSyncConfigData::OutlookWork { .. }) => "outlook-work",
        Some(mxr_protocol::AccountSyncConfigData::Jmap { .. }) => "jmap",
        Some(mxr_protocol::AccountSyncConfigData::Pop3 { .. }) => "pop3",
        Some(mxr_protocol::AccountSyncConfigData::Fake) => "fake",
        None => "none",
    }
}

pub(super) fn account_send_kind(account: &mxr_protocol::AccountConfigData) -> &'static str {
    match account.send {
        Some(mxr_protocol::AccountSendConfigData::Gmail) => "gmail",
        Some(mxr_protocol::AccountSendConfigData::Jmap) => "jmap",
        Some(mxr_protocol::AccountSendConfigData::Smtp { .. }) => "smtp",
        Some(mxr_protocol::AccountSendConfigData::OutlookPersonal { .. }) => "outlook",
        Some(mxr_protocol::AccountSendConfigData::OutlookWork { .. }) => "outlook-work",
        Some(mxr_protocol::AccountSendConfigData::Fake) => "fake",
        None => "none",
    }
}

pub(super) fn account_has_inline_imap_password(account: &mxr_protocol::AccountConfigData) -> bool {
    matches!(
        account.sync,
        Some(mxr_protocol::AccountSyncConfigData::Imap {
            password: Some(ref password),
            ..
        }) if !password.is_empty()
    )
}

pub(super) fn account_has_inline_smtp_password(account: &mxr_protocol::AccountConfigData) -> bool {
    matches!(
        account.send,
        Some(mxr_protocol::AccountSendConfigData::Smtp {
            password: Some(ref password),
            ..
        }) if !password.is_empty()
    )
}

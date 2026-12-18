use crate::{
    auth::BridgeError, remote_authority::RemoteAuthority, remote_passkey::PasskeyService, AppState,
    WebServerConfig,
};
use axum::{
    extract::{Form, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post, put},
    Json, Router,
};
use mxr_client::{ClientError, IpcConnection};
use mxr_core::RemoteSecret;
use mxr_protocol::{
    ClientKind, RemoteRequest, RemoteResponse, Request as IpcRequest, ResponseData,
};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const COOKIE: &str = "__Host-mxr-session";
const LOGIN: &str = include_str!("remote_signin.html");
const MAX_SIGN_IN_FAILURES: usize = 10;
const SIGN_IN_WINDOW: Duration = Duration::from_secs(60);
const LOGIN_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";

struct SignInLimiter {
    failures: Mutex<VecDeque<Instant>>,
}

impl SignInLimiter {
    fn new() -> Self {
        Self {
            failures: Mutex::new(VecDeque::new()),
        }
    }

    fn prune(queue: &mut VecDeque<Instant>, now: Instant) {
        while let Some(&front) = queue.front() {
            if now.saturating_duration_since(front) >= SIGN_IN_WINDOW {
                queue.pop_front();
            } else {
                break;
            }
        }
    }

    fn allow(&self) -> bool {
        let now = Instant::now();
        let mut queue = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::prune(&mut queue, now);
        queue.len() < MAX_SIGN_IN_FAILURES
    }

    fn record_failure(&self) {
        let now = Instant::now();
        let mut queue = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::prune(&mut queue, now);
        queue.push_back(now);
    }

    fn reset(&self) {
        let mut queue = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.clear();
    }
}

enum BrowserCredential {
    AccessKey {
        client_id: String,
        mail_secret: RemoteSecret,
    },
    OneTimeCode(RemoteSecret),
}

fn parse_credential(raw: &str) -> Option<BrowserCredential> {
    let trimmed = raw.trim();
    if let Some((client_id, secret)) = trimmed.split_once(':') {
        if uuid::Uuid::parse_str(client_id).is_ok() && valid_secret(secret) {
            return Some(BrowserCredential::AccessKey {
                client_id: client_id.into(),
                mail_secret: RemoteSecret::new(secret.into()),
            });
        }
        return None;
    }
    if valid_secret(trimmed) {
        return Some(BrowserCredential::OneTimeCode(RemoteSecret::new(
            trimmed.into(),
        )));
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProofKind {
    BrowserCookie,
    NativeBearer,
}

#[derive(Clone)]
pub(crate) struct Proof {
    pub id: String,
    pub secret: RemoteSecret,
    pub parent: String,
    pub kind: ProofKind,
    pub authority: Arc<RemoteAuthority>,
    pub peer_protocol: u32,
}

/// The protocol the remote client declared on this request.
pub(crate) fn peer_protocol(headers: &HeaderMap) -> u32 {
    mxr_protocol::declared_peer_protocol(
        headers
            .get(mxr_protocol::PEER_PROTOCOL_HEADER)
            .and_then(|value| value.to_str().ok()),
    )
}

tokio::task_local! { static PROOF: Proof; }

pub(crate) fn proof() -> Option<Proof> {
    PROOF.try_with(Clone::clone).ok()
}

pub(super) fn session_id() -> Option<String> {
    proof().map(|p| p.parent)
}

pub(super) fn observe_client_error(error: &ClientError) {
    if let Some(proof) = proof() {
        proof
            .authority
            .observe_client_error(&proof.id, &proof.secret, error);
    }
}

pub(super) async fn connect(path: &Path, source: ClientKind) -> Result<IpcConnection, ClientError> {
    let connection = IpcConnection::connect(path, source).await?;
    Ok(match proof() {
        Some(proof) => connection.with_remote_admission(proof.id, proof.secret),
        None => connection,
    })
}

#[derive(Clone)]
pub(crate) struct BrowserState {
    pub(crate) app: AppState,
    pub(crate) origin: String,
    pub(crate) authority: String,
    pub(crate) authority_client: Arc<RemoteAuthority>,
    pub(crate) passkeys: Option<Arc<PasskeyService>>,
    sign_in_limiter: Arc<SignInLimiter>,
}

#[cfg(test)]
pub(super) fn router(socket: std::path::PathBuf, origin: &str) -> Result<Router, std::io::Error> {
    router_with_authority(RemoteAuthority::new(socket), origin)
}

pub(super) fn router_with_authority(
    authority_client: Arc<RemoteAuthority>,
    origin: &str,
) -> Result<Router, std::io::Error> {
    let url = url::Url::parse(origin).map_err(std::io::Error::other)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(std::io::Error::other(
            "Browser gateway requires an HTTPS origin without a path, credentials, query or fragment",
        ));
    }
    let origin = url.origin().ascii_serialization();
    let authority = origin.trim_start_matches("https://").to_string();
    let passkeys = PasskeyService::new(&origin).ok().map(Arc::new);
    let token = format!(
        "{}{}",
        uuid::Uuid::now_v7().simple(),
        uuid::Uuid::now_v7().simple()
    );
    let config = WebServerConfig::new(authority_client.socket().to_path_buf(), token)
        .with_auto_local_token(false)
        .with_host_allowlist(vec![url.host_str().unwrap_or_default().into()]);
    let app = AppState::new(config);
    let state = Arc::new(BrowserState {
        app: app.clone(),
        origin,
        authority,
        authority_client,
        passkeys,
        sign_in_limiter: Arc::new(SignInLimiter::new()),
    });
    let push = crate::remote_push::RemotePushService::new(state.authority_client.socket());
    Ok(crate::router::app_with_state(app)
        .route("/api/v1/remote/ready", get(ready).with_state(state.clone()))
        .route(
            "/api/v1/remote/push/register",
            post(crate::remote_push::register_push)
                .delete(crate::remote_push::unregister_push)
                .with_state(push.clone()),
        )
        .route(
            "/api/v1/remote/push/preferences",
            get(crate::remote_push::get_push_preferences)
                .post(crate::remote_push::update_push_preferences)
                .with_state(push),
        )
        .route(
            "/api/v1/remote/browser-session",
            post(claim).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/auth/status",
            get(crate::remote_passkey::auth_status).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/auth/signin.css",
            get(|| async { crate::remote_passkey::signin_css() }),
        )
        .route(
            "/api/v1/remote/auth/signin.js",
            get(|| async { crate::remote_passkey::signin_js() }),
        )
        .route(
            "/api/v1/remote/auth/passkey/start",
            post(crate::remote_passkey::passkey_auth_start).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/auth/passkey/finish",
            post(crate::remote_passkey::passkey_auth_finish).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/auth/approval/start",
            post(crate::remote_passkey::approval_start).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/auth/approval/poll",
            post(crate::remote_passkey::approval_poll).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/auth/approval/cancel",
            post(crate::remote_passkey::approval_cancel).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/auth/qr/claim",
            post(crate::remote_passkey::qr_claim).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/overview",
            get(crate::remote_passkey::access_overview).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/passkeys/start",
            post(crate::remote_passkey::passkey_register_start).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/passkeys/finish",
            post(crate::remote_passkey::passkey_register_finish).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/passkeys/{id}",
            put(crate::remote_passkey::passkey_rename)
                .delete(crate::remote_passkey::passkey_delete)
                .with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/qr",
            post(crate::remote_passkey::issue_qr).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/browser-approvals/{id}/approve",
            post(crate::remote_passkey::approve_browser).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/browser-approvals/{id}/reject",
            post(crate::remote_passkey::reject_browser).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/pairings/{id}/approve",
            post(crate::remote_passkey::approve_device_pairing).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/pairings/{id}/reject",
            post(crate::remote_passkey::reject_device_pairing).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/clients/{id}/revoke",
            post(crate::remote_passkey::revoke_device_client).with_state(state.clone()),
        )
        .route(
            "/api/v1/remote/access/sign-out",
            post(crate::remote_passkey::sign_out).with_state(state.clone()),
        )
        .merge(crate::remote_admin::routes(state.clone()))
        .layer(axum::middleware::from_fn_with_state(state, authorize))
        .layer(axum::middleware::from_fn(browser_security_headers)))
}

pub(super) fn native_bearer_router(authority_client: Arc<RemoteAuthority>) -> Router {
    let token = format!(
        "{}{}",
        uuid::Uuid::now_v7().simple(),
        uuid::Uuid::now_v7().simple()
    );
    let config = WebServerConfig::new(authority_client.socket().to_path_buf(), token)
        .with_auto_local_token(false);
    let app = AppState::new(config);
    let push = crate::remote_push::RemotePushService::new(authority_client.socket());
    let state = Arc::new(BrowserState {
        app: app.clone(),
        origin: String::new(),
        authority: String::new(),
        authority_client,
        passkeys: None,
        sign_in_limiter: Arc::new(SignInLimiter::new()),
    });
    crate::router::native_api_with_state(app)
        .route("/api/v1/remote/ready", get(ready).with_state(state.clone()))
        .route(
            "/api/v1/remote/push/register",
            post(crate::remote_push::register_push)
                .delete(crate::remote_push::unregister_push)
                .with_state(push.clone()),
        )
        .route(
            "/api/v1/remote/push/preferences",
            get(crate::remote_push::get_push_preferences)
                .post(crate::remote_push::update_push_preferences)
                .with_state(push),
        )
        .merge(crate::remote_admin::routes(state.clone()))
        .layer(axum::middleware::from_fn_with_state(
            state,
            authorize_native_bearer,
        ))
        .layer(axum::middleware::from_fn(browser_security_headers))
}

async fn browser_security_headers(request: Request, next: Next) -> Response {
    let mut response = crate::middleware::security_headers(request, next).await;
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    response
}

pub(crate) fn cookie_from_headers(
    headers: &HeaderMap,
    authority: &Arc<RemoteAuthority>,
) -> Option<Proof> {
    let mut matches = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .filter_map(|part| part.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE);
    let (_, value) = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let (id, secret) = value.rsplit_once(':')?;
    let uuid = id.strip_prefix("browser:")?;
    if uuid::Uuid::parse_str(uuid).is_err() || !valid_secret(secret) {
        return None;
    }
    Some(Proof {
        id: id.into(),
        secret: RemoteSecret::new(secret.into()),
        parent: String::new(),
        kind: ProofKind::BrowserCookie,
        authority: authority.clone(),
        peer_protocol: peer_protocol(headers),
    })
}

fn cookie(request: &Request, authority: &Arc<RemoteAuthority>) -> Option<Proof> {
    cookie_from_headers(request.headers(), authority)
}

pub(crate) fn session_cookie_header(
    session_id: &str,
    mail_secret: &RemoteSecret,
    expires_at: i64,
) -> Option<HeaderValue> {
    let age = (expires_at - chrono::Utc::now().timestamp()).max(0);
    let value = format!(
        "{COOKIE}={session_id}:{}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={age}",
        mail_secret.expose()
    );
    HeaderValue::from_str(&value).ok()
}

fn bearer_proof(request: &Request, authority: &Arc<RemoteAuthority>) -> Option<Proof> {
    let raw = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())?
        .strip_prefix("Bearer ")?;
    let (id, secret) = raw.split_once(':')?;
    if id.is_empty() || id.starts_with("browser:") || !valid_secret(secret) {
        return None;
    }
    Some(Proof {
        id: id.into(),
        secret: RemoteSecret::new(secret.into()),
        parent: String::new(),
        kind: ProofKind::NativeBearer,
        authority: authority.clone(),
        peer_protocol: peer_protocol(request.headers()),
    })
}

fn valid_secret(secret: &str) -> bool {
    secret.len() == 64
        && secret
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn unauthorized_json() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({
            "error": "unauthorized",
            "code": "unauthorized"
        })),
    )
        .into_response()
}

fn is_blocked_remote_path(path: &str) -> bool {
    path.contains("/attachments/open")
        || path.contains("/attachments/download")
        || path.contains("/admin/diagnostics")
}

async fn authorize(
    State(state): State<Arc<BrowserState>>,
    request: Request,
    next: Next,
) -> Response {
    if request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        != Some(state.authority.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|h| h.to_str().ok());
    let sec_fetch_site = request
        .headers()
        .get("sec-fetch-site")
        .and_then(|h| h.to_str().ok());
    let websocket = request.headers().get(header::UPGRADE).is_some();
    let path = request.uri().path();
    let cookie_proof = cookie(&request, &state.authority_client);
    let native_bearer_attempt = path.starts_with("/api/")
        && path != "/api/v1/remote/browser-session"
        && path != "/api/v1/remote/browser-launch"
        && !path.starts_with("/api/v1/remote/auth/")
        && !path.starts_with("/api/v1/remote/access/")
        && cookie_proof.is_none()
        && request.headers().get(header::AUTHORIZATION).is_some();

    let proof = if native_bearer_attempt {
        if origin.is_some() || sec_fetch_site.is_some_and(|v| v.eq_ignore_ascii_case("cross-site"))
        {
            return StatusCode::FORBIDDEN.into_response();
        }
        let Some(proof) = bearer_proof(&request, &state.authority_client) else {
            return unauthorized_json();
        };
        proof
    } else {
        if (request.method() != Method::GET && request.method() != Method::HEAD || websocket)
            && origin != Some(state.origin.as_str())
        {
            return StatusCode::FORBIDDEN.into_response();
        }
        if origin.is_some_and(|origin| origin != state.origin) {
            return StatusCode::FORBIDDEN.into_response();
        }
        if request.method() == Method::GET && path == "/api/v1/remote/browser-launch" {
            return login();
        }
        if path == "/api/v1/remote/browser-session" || path.starts_with("/api/v1/remote/auth/") {
            return next.run(request).await;
        }
        if !path.starts_with("/api/") {
            if let Some(proof) = cookie_proof {
                if state
                    .authority_client
                    .authenticate_owner(&proof.id, &proof.secret)
                    .await
                    .is_ok()
                {
                    return next.run(request).await;
                }
            }
            if path.starts_with("/assets/") {
                return next.run(request).await;
            }
            return login();
        }
        let Some(proof) = cookie_proof else {
            return unauthorized_json();
        };
        proof
    };

    run_authorized(state, proof, request, next).await
}

async fn authorize_native_bearer(
    State(state): State<Arc<BrowserState>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if !path.starts_with("/api/")
        || path == "/api/v1/remote/browser-session"
        || path == "/api/v1/remote/browser-launch"
        || request.headers().get(header::AUTHORIZATION).is_none()
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|h| h.to_str().ok());
    let sec_fetch_site = request
        .headers()
        .get("sec-fetch-site")
        .and_then(|h| h.to_str().ok());
    if origin.is_some() || sec_fetch_site.is_some_and(|v| v.eq_ignore_ascii_case("cross-site")) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(proof) = bearer_proof(&request, &state.authority_client) else {
        return unauthorized_json();
    };
    run_authorized(state, proof, request, next).await
}

async fn run_authorized(
    state: Arc<BrowserState>,
    mut proof: Proof,
    mut request: Request,
    next: Next,
) -> Response {
    match state
        .authority_client
        .authenticate_owner(&proof.id, &proof.secret)
        .await
    {
        Ok(parent) => proof.parent = parent,
        Err(StatusCode::UNAUTHORIZED) => return unauthorized_json(),
        Err(status) => return status.into_response(),
    }

    let path = request.uri().path();
    let outcome_query = (request.method() == Method::GET
        && (path == "/api/v1/remote/ready"
            || path.starts_with("/api/v1/mail/send-outcomes/")
            || path.starts_with("/api/v1/mail/jobs/")))
        || (request.method() == Method::POST && path == "/api/v1/mail/archive-operations/query");
    if !touch_proof(&proof).await && !outcome_query {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if path == "/api/v1/auth/local-token" {
        if proof.kind == ProofKind::NativeBearer {
            return StatusCode::FORBIDDEN.into_response();
        }
        return axum::Json(
            serde_json::json!({"token":"browser-session","source":"cookie-session"}),
        )
        .into_response();
    }
    if is_blocked_remote_path(path) {
        return StatusCode::FORBIDDEN.into_response();
    }
    request.headers_mut().insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", state.app.config.auth_token))
            .unwrap_or_else(|_| HeaderValue::from_static("invalid")),
    );
    if request.method() != Method::GET
        && request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|h| h.to_str().ok())
            .is_some_and(is_json)
    {
        let (parts, body) = request.into_parts();
        let bytes = match axum::body::to_bytes(body, 16 * 1024 * 1024).await {
            Ok(bytes) => bytes,
            Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        };
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            if let Some(path) = value.get("draft_path").and_then(|p| p.as_str()) {
                if validate_compose_path(Path::new(path), &proof.parent)
                    .await
                    .is_err()
                {
                    return StatusCode::FORBIDDEN.into_response();
                }
            }
        }
        request = Request::from_parts(parts, axum::body::Body::from(bytes));
    }
    let mut response = PROOF.scope(proof, next.run(request)).await;
    if !response.headers().contains_key(header::CACHE_CONTROL) {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

async fn ready(
    State(state): State<Arc<BrowserState>>,
) -> Result<Json<serde_json::Value>, BridgeError> {
    let mut connection = connect(&state.app.config.socket_path, ClientKind::Web)
        .await
        .map_err(crate::map_bridge_error)?;
    match connection
        .request(IpcRequest::GetRemoteReady)
        .await
        .map_err(crate::map_bridge_error)?
    {
        ResponseData::RemoteReady {
            protocol_version,
            min_protocol_version,
            host_id,
            workspace,
            client_id,
            mut capabilities,
            accepting_mail,
            shutdown_deadline_at,
            boot_id,
            ..
        } => {
            mxr_protocol::project_capability_list_for_peer(
                &mut capabilities,
                proof().map_or(mxr_protocol::MIN_COMPATIBLE_IPC_PROTOCOL_VERSION, |proof| {
                    proof.peer_protocol
                }),
            );
            Ok(Json(serde_json::json!({
            "protocol_version": protocol_version,
            "min_protocol_version": min_protocol_version,
            "host_id": host_id,
            "workspace": workspace,
            "client_id": client_id,
            "capabilities": capabilities,
            "accepting_mail": accepting_mail,
            "shutdown_deadline_at": shutdown_deadline_at,
            "boot_id": boot_id,
            "web_enabled": !state.origin.is_empty(),
            })))
        }
        _ => Err(BridgeError::UnexpectedResponse),
    }
}

#[derive(Deserialize)]
struct Claim {
    code: String,
}

async fn issue_session(
    state: &BrowserState,
    replace_session: Option<(String, RemoteSecret)>,
    credential: BrowserCredential,
    wants_json: bool,
) -> Response {
    let request = match credential {
        BrowserCredential::AccessKey {
            client_id,
            mail_secret,
        } => RemoteRequest::ClaimBrowserKey {
            client_id,
            mail_secret,
            replace_session,
        },
        BrowserCredential::OneTimeCode(code) => RemoteRequest::ClaimBrowserCode {
            code,
            replace_session,
        },
    };
    match state.authority_client.call_authority(request).await {
        Ok(ResponseData::RemoteAuthority {
            response:
                RemoteResponse::BrowserSession {
                    session_id,
                    mail_secret,
                    expires_at,
                },
        }) => {
            state.sign_in_limiter.reset();
            let mut response = if wants_json {
                (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
            } else {
                Redirect::to("/").into_response()
            };
            if let Some(value) = session_cookie_header(&session_id, &mail_secret, expires_at) {
                response.headers_mut().insert(header::SET_COOKIE, value);
            }
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response.headers_mut().insert(
                header::HeaderName::from_static("clear-site-data"),
                HeaderValue::from_static("\"cache\", \"storage\""),
            );
            if !wants_json {
                response.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/html; charset=utf-8"),
                );
            }
            response
        }
        Err(StatusCode::SERVICE_UNAVAILABLE) => sign_in_error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "host_unavailable",
            "The mxr mail daemon is unavailable. Try again in a moment.",
            wants_json,
        ),
        Err(_) | Ok(_) => {
            state.sign_in_limiter.record_failure();
            sign_in_error_response(
                StatusCode::UNAUTHORIZED,
                "invalid_credential",
                "That key or code is invalid or expired. Check it and try again.",
                wants_json,
            )
        }
    }
}

async fn claim(
    State(state): State<Arc<BrowserState>>,
    headers: axum::http::HeaderMap,
    Form(form): Form<Claim>,
) -> Response {
    let wants_json = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("application/json"));
    if !state.sign_in_limiter.allow() {
        return sign_in_error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Too many failed sign-in attempts. Wait a minute and try again.",
            wants_json,
        );
    }
    let Some(credential) = parse_credential(&form.code) else {
        state.sign_in_limiter.record_failure();
        return sign_in_error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_credential",
            "That key or code is invalid or expired. Check it and try again.",
            wants_json,
        );
    };
    let existing = cookie_from_headers(&headers, &state.authority_client)
        .map(|proof| (proof.id, proof.secret));
    issue_session(&state, existing, credential, wants_json).await
}

pub(super) async fn status(socket: &Path) -> Result<ResponseData, BridgeError> {
    let mut connection = connect(socket, ClientKind::Web)
        .await
        .map_err(crate::map_bridge_error)?;
    let ready = connection
        .request(IpcRequest::GetRemoteReady)
        .await
        .map_err(crate::map_bridge_error)?;
    let ResponseData::RemoteReady {
        accepting_mail,
        protocol_version,
        draft_revision_supported,
        send_outcome_supported,
        attachment_transfer_supported,
        draft_attachment_upload_supported,
        capabilities,
        ..
    } = ready
    else {
        return Err(BridgeError::UnexpectedResponse);
    };
    if !accepting_mail {
        return Err(BridgeError::Connect(
            "Remote host is stopping; retain drafts and reconnect when it returns".into(),
        ));
    }
    let accounts = match connection
        .request(IpcRequest::ListAccounts)
        .await
        .map_err(crate::map_bridge_error)?
    {
        ResponseData::Accounts { accounts } => {
            accounts.iter().map(|a| a.name.clone()).collect::<Vec<_>>()
        }
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    let total = match connection
        .request(IpcRequest::Count {
            query: String::new(),
            account_id: None,
            mode: None,
        })
        .await
        .map_err(crate::map_bridge_error)?
    {
        ResponseData::Count { count } => count,
        _ => return Err(BridgeError::UnexpectedResponse),
    };
    serde_json::from_value(serde_json::json!({
        "kind": "Status",
        "uptime_secs": 0,
        "accounts": accounts,
        "total_messages": total,
        "protocol_version": protocol_version,
        "workspace_owner_supported": true,
        "draft_revision_supported": draft_revision_supported,
        "send_outcome_supported": send_outcome_supported,
        "attachment_transfer_supported": attachment_transfer_supported,
        "draft_attachment_upload_supported": draft_attachment_upload_supported,
        "archive_recovery_supported": capabilities.contains(&mxr_core::RemoteCapability::MailTriage),
    }))
    .map_err(|_| BridgeError::UnexpectedResponse)
}

pub(super) async fn validate_compose_path(path: &Path, parent: &str) -> Result<(), ()> {
    let root = mxr_compose::private_tmp::private_scratch_dir().map_err(|_| ())?;
    let root = tokio::fs::canonicalize(root).await.map_err(|_| ())?;
    let actual = tokio::fs::canonicalize(path).await.map_err(|_| ())?;
    if !actual.starts_with(root) {
        return Err(());
    }
    let bytes = tokio::fs::read(crate::draft_session_metadata_path(&actual))
        .await
        .map_err(|_| ())?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| ())?;
    if value.get("compose_browser").and_then(|v| v.as_str()) != Some(parent) {
        return Err(());
    }
    Ok(())
}

pub(super) async fn validate_current() -> bool {
    let Some(proof) = proof() else {
        return true;
    };
    let valid = proof
        .authority
        .is_authenticated(&proof.id, &proof.secret)
        .await;
    if valid {
        let _ = touch_proof(&proof).await;
    }
    valid
}

pub(super) async fn with_proof<F: std::future::Future>(
    proof: Option<Proof>,
    future: F,
) -> F::Output {
    match proof {
        Some(proof) => PROOF.scope(proof, future).await,
        None => future.await,
    }
}

pub(super) async fn events(
    socket: axum::extract::ws::WebSocket,
    path: std::path::PathBuf,
    proof: Option<Proof>,
) {
    match proof {
        Some(proof) => PROOF.scope(proof, crate::bridge_events(socket, path)).await,
        None => crate::bridge_events(socket, path).await,
    }
}

#[cfg(test)]
mod tests;

fn is_json(content_type: &str) -> bool {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime == "application/json" || (mime.starts_with("application/") && mime.ends_with("+json"))
}

pub(super) fn public_event(mut event: mxr_protocol::DaemonEvent) -> mxr_protocol::DaemonEvent {
    use mxr_protocol::DaemonEvent;
    match &mut event {
        DaemonEvent::SyncError { error, .. } | DaemonEvent::OperationFailed { error, .. } => {
            *error = "Remote operation failed; inspect host diagnostics".into();
        }
        DaemonEvent::OperationStarted { message, .. }
        | DaemonEvent::OperationProgress { message, .. }
        | DaemonEvent::OperationCompleted { message, .. }
        | DaemonEvent::OperationCancelled { message, .. } => {
            *message = "Remote operation state changed".into();
        }
        DaemonEvent::MutationReconciliationFailed { error_summary, .. } => {
            *error_summary =
                "Remote change could not be reconciled; refresh mail and inspect host diagnostics"
                    .into();
        }
        _ => (),
    }
    event
}

async fn touch_proof(proof: &Proof) -> bool {
    let (session_id, surface) = match proof.kind {
        ProofKind::BrowserCookie => {
            let Some(session_id) = proof.id.strip_prefix("browser:") else {
                return false;
            };
            (session_id, "web")
        }
        ProofKind::NativeBearer => ("http-bearer", "desktop"),
    };
    proof
        .authority
        .touch(&proof.id, &proof.secret, session_id, surface, false)
        .await
}

pub(super) fn event_visible(parent: &str, event: &mxr_protocol::DaemonEvent) -> bool {
    match event {
        mxr_protocol::DaemonEvent::AssistantUpdated {
            conversation_id, ..
        } => conversation_id.starts_with(&format!("asst_remote_{parent}_")),
        _ => true,
    }
}

fn sign_in_error_response(
    status: StatusCode,
    code: &str,
    message: &str,
    wants_json: bool,
) -> Response {
    if wants_json {
        return (
            status,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({ "error": code, "message": message })),
        )
            .into_response();
    }
    login_response(status, Some(message))
}

fn login_html(error: Option<&str>) -> String {
    match error {
        Some(message) => LOGIN.replace(
            r#"<div id="status-banner" class="banner" role="status" aria-live="polite" hidden></div>"#,
            &format!(
                r#"<div id="status-banner" class="banner error" role="alert" aria-live="polite">{message}</div>"#
            ),
        ),
        None => LOGIN.to_string(),
    }
}

fn login_response(status: StatusCode, error: Option<&str>) -> Response {
    (
        status,
        [
            (header::CONTENT_SECURITY_POLICY, LOGIN_CSP),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(login_html(error)),
    )
        .into_response()
}

fn login() -> Response {
    login_response(StatusCode::OK, None)
}

use crate::openapi_schemas::{
    RemoteAccessOverviewResponse, RemoteBrowserApprovalResponse, RemoteDeviceClientResponse,
    RemoteDevicePairingResponse, RemotePasskeyResponse, RemotePasskeyStartResponse,
    RemoteQrTicketResponse,
};
use crate::remote_authority::RemoteAuthority;
use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine;
use mxr_core::{RegisteredClient, RemoteCapability, RemotePasskeyRecord, RemoteSecret};
use mxr_protocol::{RemoteRequest, RemoteResponse, ResponseData};
use qrcode::{render::svg, QrCode};
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc};
use webauthn_rs::prelude::{
    DiscoverableAuthentication, Passkey, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, Url, Uuid, Webauthn, WebauthnBuilder,
};

use super::remote_browser::{self, cookie_from_headers, session_cookie_header, BrowserState};

const CEREMONY_TTL: i64 = 120;
const MAX_CEREMONIES: usize = 32;

pub(crate) struct PasskeyService {
    webauthn: Webauthn,
    rp_id: String,
    reg_states: std::sync::Mutex<HashMap<String, (PasskeyRegistration, String, i64)>>,
    auth_states: std::sync::Mutex<HashMap<String, (DiscoverableAuthentication, i64)>>,
}

impl PasskeyService {
    pub(crate) fn new(origin: &str) -> Result<Self, std::io::Error> {
        let rp_origin = Url::parse(origin).map_err(std::io::Error::other)?;
        let rp_id = rp_origin
            .host_str()
            .ok_or_else(|| std::io::Error::other("Missing host in public origin"))?
            .to_string();
        let builder = WebauthnBuilder::new(&rp_id, &rp_origin)
            .map_err(std::io::Error::other)?
            .rp_name("mxr");
        let webauthn = builder.build().map_err(std::io::Error::other)?;
        Ok(Self {
            webauthn,
            rp_id,
            reg_states: std::sync::Mutex::new(HashMap::new()),
            auth_states: std::sync::Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn rp_id(&self) -> &str {
        &self.rp_id
    }

    fn insert_reg(&self, state: PasskeyRegistration, user_id: String, now: i64) -> String {
        let mut map = self
            .reg_states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, (_, _, exp)| *exp > now);
        if map.len() >= MAX_CEREMONIES {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (_, _, exp))| *exp)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        let id = uuid::Uuid::now_v7().to_string();
        map.insert(id.clone(), (state, user_id, now + CEREMONY_TTL));
        id
    }

    fn take_reg(&self, id: &str, now: i64) -> Option<(PasskeyRegistration, String)> {
        let mut map = self
            .reg_states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, (_, _, exp)| *exp > now);
        map.remove(id)
            .and_then(|(s, uid, exp)| (exp > now).then_some((s, uid)))
    }

    fn insert_auth(&self, state: DiscoverableAuthentication, now: i64) -> String {
        let mut map = self
            .auth_states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, (_, exp)| *exp > now);
        if map.len() >= MAX_CEREMONIES {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (_, exp))| *exp)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        let id = uuid::Uuid::now_v7().to_string();
        map.insert(id.clone(), (state, now + CEREMONY_TTL));
        id
    }

    fn take_auth(&self, id: &str, now: i64) -> Option<DiscoverableAuthentication> {
        let mut map = self
            .auth_states
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, (_, exp)| *exp > now);
        map.remove(id).and_then(|(s, exp)| (exp > now).then_some(s))
    }
}

fn workspace_user_uuid(workspace_id: &str) -> (Uuid, String) {
    let parsed = Uuid::parse_str(workspace_id)
        .unwrap_or_else(|_| Uuid::new_v5(&Uuid::NAMESPACE_OID, workspace_id.as_bytes()));
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(parsed.as_bytes());
    (parsed, encoded)
}

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn extract_aaguid(reg: &RegisterPublicKeyCredential) -> String {
    let Ok(val) = serde_json::to_value(reg) else {
        return "00000000-0000-0000-0000-000000000000".into();
    };
    let Some(att_str) = val
        .get("response")
        .and_then(|r| r.get("attestationObject"))
        .and_then(|v| v.as_str())
    else {
        return "00000000-0000-0000-0000-000000000000".into();
    };
    let Ok(att_bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(att_str) else {
        return "00000000-0000-0000-0000-000000000000".into();
    };
    let Ok(cbor) = serde_cbor_extract_auth_data(&att_bytes) else {
        return "00000000-0000-0000-0000-000000000000".into();
    };
    if cbor.len() < 55 || (cbor[32] & 0x40) == 0 {
        return "00000000-0000-0000-0000-000000000000".into();
    }
    let Ok(bytes) = <[u8; 16]>::try_from(&cbor[37..53]) else {
        return "00000000-0000-0000-0000-000000000000".into();
    };
    Uuid::from_bytes(bytes).to_string()
}

fn serde_cbor_extract_auth_data(att_bytes: &[u8]) -> Result<Vec<u8>, ()> {
    let needle = b"authData";
    let pos = att_bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .ok_or(())?;
    let mut i = pos + needle.len();
    let header = *att_bytes.get(i).ok_or(())?;
    i += 1;
    if (header >> 5) != 2 {
        return Err(());
    }
    let ai = header & 0x1f;
    let len: usize = match ai {
        0..=23 => ai as usize,
        24 => *att_bytes.get(i).ok_or(())? as usize,
        25 => {
            let hi = *att_bytes.get(i).ok_or(())? as usize;
            let lo = *att_bytes.get(i + 1).ok_or(())? as usize;
            (hi << 8) | lo
        }
        _ => return Err(()),
    };
    let start = match ai {
        0..=23 => i,
        24 => i + 1,
        25 => i + 2,
        _ => return Err(()),
    };
    let end = start.checked_add(len).ok_or(())?;
    if end > att_bytes.len() {
        return Err(());
    }
    Ok(att_bytes[start..end].to_vec())
}

fn passkey_metadata(passkey: &Passkey) -> (String, bool, Vec<String>) {
    let val = serde_json::to_value(passkey).unwrap_or(serde_json::Value::Null);
    let cred = val.get("cred");
    let backup_eligible = cred
        .and_then(|c| c.get("backup_eligible"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let backup_state = cred
        .and_then(|c| c.get("backup_state"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let transports = cred
        .and_then(|c| c.get("transports"))
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let device_type = if backup_eligible {
        "multiDevice".into()
    } else {
        "singleDevice".into()
    };
    (device_type, backup_state, transports)
}

fn known_aaguid_name(aaguid: &str) -> Option<&'static str> {
    match aaguid {
        "fbfc3007-154e-4ecc-8c0b-6e020557d7bd" => Some("iCloud Keychain"),
        "bada5566-a7aa-401f-bd96-45619a55120d" => Some("1Password"),
        "ea9b8d66-4d01-1d21-3ce4-b6b48cb575d4" => Some("Google Password Manager"),
        "d548826e-79b4-db40-a3d8-11116f7e8349" => Some("Bitwarden"),
        "adce0002-35bc-c60a-648b-0b25f1f05503" => Some("Chrome on Mac"),
        "08987058-cadc-4b81-b6e1-30de50dcbe96" => Some("Windows Hello"),
        "9ddd1817-af5a-4672-a2b9-3e3dd95000a9" => Some("Windows Hello"),
        "2fc0579f-8113-47ea-b116-bb5a8db9202a" => Some("YubiKey 5"),
        "fa2b99dc-9e39-4257-8f92-4a30d23c4118" => Some("YubiKey 5 NFC"),
        "dd4ec289-e01d-41c9-bb89-70fa845d4bf2" => Some("iCloud Keychain (Managed)"),
        "531126d6-e717-415c-9320-3d9aa6981239" => Some("Dashlane"),
        "b5397666-4885-aa6b-cebf-e52262a439a2" => Some("Proton Pass"),
        _ => None,
    }
}

fn device_name_from_headers(headers: &HeaderMap, requested: Option<&str>) -> String {
    if let Some(name) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        return name.chars().filter(|c| !c.is_control()).take(80).collect();
    }
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let browser = if ua.contains("Firefox/") {
        "Firefox"
    } else if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("Chrome/") || ua.contains("CriOS/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else {
        "Browser"
    };
    let os = if ua.contains("iPhone") {
        "iPhone"
    } else if ua.contains("iPad") {
        "iPad"
    } else if ua.contains("Macintosh") || ua.contains("Mac OS X") {
        "Mac"
    } else if ua.contains("Android") {
        "Android"
    } else if ua.contains("Windows") {
        "Windows"
    } else if ua.contains("Linux") {
        "Linux"
    } else {
        ""
    };
    if os.is_empty() {
        browser.into()
    } else {
        format!("{browser} on {os}")
    }
}

fn json_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({ "error": code, "message": message })),
    )
        .into_response()
}

fn session_json_response(
    session_id: &str,
    mail_secret: &RemoteSecret,
    expires_at: i64,
    payload: serde_json::Value,
) -> Response {
    let mut response = (StatusCode::OK, Json(payload)).into_response();
    if let Some(cookie) = session_cookie_header(session_id, mail_secret, expires_at) {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::HeaderName::from_static("clear-site-data"),
        HeaderValue::from_static("\"cache\", \"storage\""),
    );
    response
}

fn render_qr_svg(content: &str) -> Result<String, StatusCode> {
    let code = QrCode::new(content.as_bytes()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(220, 220)
        .quiet_zone(true)
        .dark_color(svg::Color("#111111"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

const OWNER_SESSION_PREFIXES: [&str; 2] = ["host-passkey:", "host-browser:"];
const MAIL_GRANTS: [RemoteCapability; 4] = [
    RemoteCapability::MailRead,
    RemoteCapability::MailSend,
    RemoteCapability::MailTriage,
    RemoteCapability::MailAi,
];

enum AccessActor {
    Owner(String),
    Device(RegisteredClient),
}

enum AccessFailure {
    Host(StatusCode),
    Scoped(crate::auth::BridgeError),
}

impl AccessFailure {
    fn respond(self, code: &str, message: &str) -> Response {
        match self {
            Self::Host(status) => json_error(status, code, message),
            Self::Scoped(error) => json_error(error.status(), error.code(), &error.to_string()),
        }
    }
}

async fn access_actor(authority: &RemoteAuthority) -> Result<AccessActor, Box<Response>> {
    let Some(proof) = remote_browser::proof() else {
        return Err(Box::new(json_error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Browser sign-in required",
        )));
    };
    if proof.kind != remote_browser::ProofKind::BrowserCookie {
        return Err(Box::new(json_error(
            StatusCode::FORBIDDEN,
            "browser_only",
            "Manage passkeys and device approvals from a signed-in browser",
        )));
    }
    let client = authority
        .call_authority(RemoteRequest::Authenticate {
            client_id: proof.id.clone(),
            mail_secret: proof.secret.clone(),
        })
        .await
        .map_err(|status| {
            Box::new(json_error(
                status,
                "unauthorized",
                "Session is no longer valid",
            ))
        })?;
    let ResponseData::RemoteAuthority {
        response: RemoteResponse::Client { client, .. },
    } = client
    else {
        return Err(Box::new(json_error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Session is no longer valid",
        )));
    };
    if OWNER_SESSION_PREFIXES
        .iter()
        .any(|prefix| client.client_id.starts_with(prefix))
    {
        return Ok(AccessActor::Owner(client.name));
    }
    if !client.capabilities.contains(&RemoteCapability::RemoteAdmin) {
        return Err(Box::new(json_error(
            StatusCode::FORBIDDEN,
            "remote_grant_required",
            &format!(
                "This browser signed in through '{}', which cannot manage devices. On the computer that runs mxr, run: mxr serve clients grant {} --allow-admin --confirm",
                client.name, client.client_id
            ),
        )));
    }
    Ok(AccessActor::Device(client))
}

async fn require_enroller(authority: &RemoteAuthority) -> Result<String, Box<Response>> {
    match access_actor(authority).await? {
        AccessActor::Owner(name) => Ok(name),
        AccessActor::Device(client)
            if MAIL_GRANTS
                .iter()
                .all(|grant| client.capabilities.contains(grant)) =>
        {
            Ok(client.name)
        }
        AccessActor::Device(_) => Err(Box::new(json_error(
            StatusCode::FORBIDDEN,
            "insufficient_capabilities",
            "Registering passkeys and issuing sign-in codes needs read, send, triage and AI access",
        ))),
    }
}

async fn access_call(
    state: &BrowserState,
    actor: &AccessActor,
    request: RemoteRequest,
) -> Result<ResponseData, AccessFailure> {
    match actor {
        AccessActor::Owner(_) => {
            let mut data = state
                .authority_client
                .call_authority(request)
                .await
                .map_err(AccessFailure::Host)?;
            if let (ResponseData::RemoteAuthority { response }, Some(proof)) =
                (&mut data, remote_browser::proof())
            {
                mxr_protocol::project_remote_response_for_peer(response, proof.peer_protocol);
            }
            Ok(data)
        }
        AccessActor::Device(_) => crate::remote_admin::call(state, request)
            .await
            .map(|response| ResponseData::RemoteAuthority { response })
            .map_err(AccessFailure::Scoped),
    }
}

pub(crate) async fn auth_status(State(state): State<Arc<BrowserState>>) -> Response {
    let Some(passkeys) = &state.passkeys else {
        return (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({
                "has_passkeys": false,
                "passkeys_supported": false,
                "rp_id": serde_json::Value::Null,
            })),
        )
            .into_response();
    };
    match state
        .authority_client
        .call_authority(RemoteRequest::HasPasskeys)
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::HasPasskeys { has_passkeys, .. },
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({
                "has_passkeys": has_passkeys,
                "passkeys_supported": true,
                "rp_id": passkeys.rp_id(),
            })),
        )
            .into_response(),
        Err(status) => json_error(status, "authority_unavailable", "Mail host unavailable"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn passkey_auth_start(State(state): State<Arc<BrowserState>>) -> Response {
    let Some(passkeys) = &state.passkeys else {
        return json_error(StatusCode::NOT_FOUND, "not_found", "Passkeys unavailable");
    };
    let (rcr, auth_state) = match passkeys.webauthn.start_discoverable_authentication() {
        Ok(pair) => pair,
        Err(_) => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "webauthn_error",
                "Could not start passkey sign-in",
            );
        }
    };
    let now = chrono::Utc::now().timestamp();
    let ceremony_id = passkeys.insert_auth(auth_state, now);
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({
            "ceremony_id": ceremony_id,
            "rp_id": passkeys.rp_id(),
            "options": rcr.public_key,
        })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub(crate) struct PasskeyAuthFinish {
    ceremony_id: String,
    credential: PublicKeyCredential,
}

pub(crate) async fn passkey_auth_finish(
    State(state): State<Arc<BrowserState>>,
    headers: HeaderMap,
    Json(body): Json<PasskeyAuthFinish>,
) -> Response {
    let Some(passkeys) = &state.passkeys else {
        return json_error(StatusCode::NOT_FOUND, "not_found", "Passkeys unavailable");
    };
    let now = chrono::Utc::now().timestamp();
    let Some(auth_state) = passkeys.take_auth(&body.ceremony_id, now) else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "expired_challenge",
            "Passkey challenge expired. Try again.",
        );
    };
    let (_, cred_id_bytes) = match passkeys
        .webauthn
        .identify_discoverable_authentication(&body.credential)
    {
        Ok(pair) => pair,
        Err(_) => {
            return json_error(
                StatusCode::UNAUTHORIZED,
                "invalid_credential",
                "Could not identify passkey",
            );
        }
    };
    let credential_id = b64url(cred_id_bytes);
    let stored = match state
        .authority_client
        .call_authority(RemoteRequest::GetPasskey {
            credential_id: credential_id.clone(),
        })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Passkey { passkey },
        }) => passkey,
        Err(status) => {
            return json_error(status, "authority_unavailable", "Mail host unavailable");
        }
        _ => None,
    };
    let Some(stored) = stored else {
        return json_error(
            StatusCode::NOT_FOUND,
            "unknown_credential",
            "This passkey is not registered on this host",
        );
    };
    let Ok(mut passkey) = serde_json::from_str::<Passkey>(&stored.passkey_json) else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "corrupt_credential",
            "Stored passkey could not be read",
        );
    };
    let auth_result = match passkeys.webauthn.finish_discoverable_authentication_v2(
        &body.credential,
        auth_state,
        &passkey,
    ) {
        Ok(result) => result,
        Err(_) => {
            return json_error(
                StatusCode::UNAUTHORIZED,
                "verification_failed",
                "Passkey verification failed",
            );
        }
    };
    passkey.update_credential(&auth_result);
    let Ok(passkey_json) = serde_json::to_string(&passkey) else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "serialize_error",
            "Could not save passkey update",
        );
    };
    let existing = cookie_from_headers(&headers, &state.authority_client)
        .map(|proof| (proof.id, proof.secret));
    match state
        .authority_client
        .call_authority(RemoteRequest::CompletePasskeyAuth {
            credential_id,
            expected_passkey_json: stored.passkey_json,
            passkey_json,
            backed_up: auth_result.backup_state(),
            replace_session: existing,
        })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response:
                RemoteResponse::BrowserSession {
                    session_id,
                    mail_secret,
                    expires_at,
                },
        }) => session_json_response(
            &session_id,
            &mail_secret,
            expires_at,
            serde_json::json!({ "ok": true }),
        ),
        Err(status) => json_error(status, "session_error", "Could not create browser session"),
        _ => json_error(
            StatusCode::UNAUTHORIZED,
            "session_error",
            "Could not create browser session",
        ),
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct ApprovalStartBody {
    #[serde(default)]
    device_name: Option<String>,
}

pub(crate) async fn approval_start(
    State(state): State<Arc<BrowserState>>,
    headers: HeaderMap,
    body: Option<Json<ApprovalStartBody>>,
) -> Response {
    let device_name = device_name_from_headers(
        &headers,
        body.as_ref().and_then(|b| b.device_name.as_deref()),
    );
    match state
        .authority_client
        .call_authority(RemoteRequest::StartBrowserApproval { device_name })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response:
                RemoteResponse::BrowserApprovalStarted {
                    approval,
                    claim_secret,
                },
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({
                "request_id": approval.request_id,
                "code": approval.code,
                "device_name": approval.device_name,
                "claim_secret": claim_secret.expose(),
                "expires_at": approval.expires_at,
            })),
        )
            .into_response(),
        Err(status) => json_error(
            status,
            "approval_start_failed",
            "Could not start device approval",
        ),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

#[derive(Deserialize)]
pub(crate) struct ApprovalPollBody {
    request_id: String,
    claim_secret: String,
}

pub(crate) async fn approval_poll(
    State(state): State<Arc<BrowserState>>,
    headers: HeaderMap,
    Json(body): Json<ApprovalPollBody>,
) -> Response {
    let existing = cookie_from_headers(&headers, &state.authority_client)
        .map(|proof| (proof.id, proof.secret));
    match state
        .authority_client
        .call_authority(RemoteRequest::PollBrowserApproval {
            request_id: body.request_id,
            claim_secret: RemoteSecret::new(body.claim_secret),
            replace_session: existing,
        })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response:
                RemoteResponse::BrowserApprovalPoll {
                    status,
                    session_id,
                    mail_secret,
                    expires_at,
                },
        }) => {
            if status == "approved" {
                if let (Some(session_id), Some(mail_secret), Some(expires_at)) =
                    (session_id, mail_secret, expires_at)
                {
                    return session_json_response(
                        &session_id,
                        &mail_secret,
                        expires_at,
                        serde_json::json!({ "status": "approved" }),
                    );
                }
            }
            (
                StatusCode::OK,
                [(header::CACHE_CONTROL, "no-store")],
                Json(serde_json::json!({ "status": status })),
            )
                .into_response()
        }
        Err(status) => json_error(status, "approval_poll_failed", "Approval request denied"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn approval_cancel(
    State(state): State<Arc<BrowserState>>,
    Json(body): Json<ApprovalPollBody>,
) -> Response {
    match state
        .authority_client
        .call_authority(RemoteRequest::CancelBrowserApproval {
            request_id: body.request_id,
            claim_secret: RemoteSecret::new(body.claim_secret),
        })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Deleted,
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({ "ok": true })),
        )
            .into_response(),
        Err(status) => json_error(
            status,
            "approval_cancel_failed",
            "Could not cancel approval",
        ),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

#[derive(Deserialize)]
pub(crate) struct QrClaimBody {
    ticket: String,
    #[serde(default)]
    device_name: Option<String>,
}

pub(crate) async fn qr_claim(
    State(state): State<Arc<BrowserState>>,
    headers: HeaderMap,
    Json(body): Json<QrClaimBody>,
) -> Response {
    let label = device_name_from_headers(&headers, body.device_name.as_deref());
    let existing = cookie_from_headers(&headers, &state.authority_client)
        .map(|proof| (proof.id, proof.secret));
    match state
        .authority_client
        .call_authority(RemoteRequest::ClaimQrTicket {
            ticket: RemoteSecret::new(body.ticket.trim().to_string()),
            label,
            replace_session: existing,
        })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response:
                RemoteResponse::BrowserSession {
                    session_id,
                    mail_secret,
                    expires_at,
                },
        }) => session_json_response(
            &session_id,
            &mail_secret,
            expires_at,
            serde_json::json!({ "ok": true }),
        ),
        Err(status) if status.is_server_error() => json_error(
            status,
            "host_unavailable",
            "Mail host unavailable. Try again.",
        ),
        Err(status) => json_error(
            status,
            "invalid_ticket",
            "This sign-in link has expired or was already used",
        ),
        _ => json_error(
            StatusCode::UNAUTHORIZED,
            "invalid_ticket",
            "This sign-in link has expired or was already used",
        ),
    }
}

pub(crate) async fn access_overview(State(state): State<Arc<BrowserState>>) -> Response {
    let actor = match access_actor(&state.authority_client).await {
        Ok(actor) => actor,
        Err(err) => return *err,
    };
    let (passkeys, workspace_id) =
        match access_call(&state, &actor, RemoteRequest::ListPasskeys).await {
            Ok(ResponseData::RemoteAuthority {
                response:
                    RemoteResponse::Passkeys {
                        passkeys,
                        workspace_id,
                    },
            }) => (passkeys, workspace_id),
            Err(failure) => return failure.respond("authority_error", "Could not list passkeys"),
            _ => {
                return json_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "unexpected_response",
                    "Unexpected response from mail host",
                );
            }
        };
    let user_id = workspace_id
        .as_deref()
        .map(|id| workspace_user_uuid(id).1)
        .unwrap_or_default();
    let browser_approvals =
        match access_call(&state, &actor, RemoteRequest::ListBrowserApprovals).await {
            Ok(ResponseData::RemoteAuthority {
                response: RemoteResponse::BrowserApprovals { approvals },
            }) => approvals,
            Err(failure) => {
                return failure.respond(
                    "authority_error",
                    "Could not load pending browser approvals",
                );
            }
            _ => {
                return json_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "unexpected_response",
                    "Unexpected response from mail host",
                );
            }
        };
    let device_pairings = match access_call(&state, &actor, RemoteRequest::Pairings).await {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Pairings { pairings },
        }) => pairings,
        Err(failure) => {
            return failure.respond("authority_error", "Could not load pending device pairings");
        }
        _ => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "unexpected_response",
                "Unexpected response from mail host",
            );
        }
    };
    let clients = match access_call(&state, &actor, RemoteRequest::Clients).await {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Clients { clients },
        }) => clients,
        Err(failure) => {
            return failure.respond("authority_error", "Could not load paired devices");
        }
        _ => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "unexpected_response",
                "Unexpected response from mail host",
            );
        }
    };
    let passkey_records: Vec<RemotePasskeyRecord> =
        passkeys.into_iter().map(|stored| stored.record).collect();
    let rp_id = state.passkeys.as_ref().map_or("", |svc| svc.rp_id());
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        Json(RemoteAccessOverviewResponse {
            rp_id: rp_id.into(),
            passkeys_supported: state.passkeys.is_some(),
            user_id,
            passkeys: passkey_records,
            browser_approvals,
            device_pairings,
            clients,
        }),
    )
        .into_response()
}

pub(crate) async fn passkey_register_start(State(state): State<Arc<BrowserState>>) -> Response {
    if let Err(err) = require_enroller(&state.authority_client).await {
        return *err;
    }
    let Some(passkeys_svc) = &state.passkeys else {
        return json_error(StatusCode::NOT_FOUND, "not_found", "Passkeys unavailable");
    };
    let (existing, workspace_id) = match state
        .authority_client
        .call_authority(RemoteRequest::ListPasskeys)
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response:
                RemoteResponse::Passkeys {
                    passkeys,
                    workspace_id,
                },
        }) => (passkeys, workspace_id),
        Err(status) => return json_error(status, "authority_error", "Could not load passkeys"),
        _ => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "unexpected_response",
                "Unexpected response from mail host",
            );
        }
    };
    let Some(workspace_id) = workspace_id else {
        return json_error(
            StatusCode::CONFLICT,
            "workspace_uninitialized",
            "Pair a host client first before registering a passkey",
        );
    };
    let (user_uuid, user_id_b64) = workspace_user_uuid(&workspace_id);
    let exclude_ids: Vec<webauthn_rs::prelude::CredentialID> = existing
        .iter()
        .filter_map(|stored| serde_json::from_str::<Passkey>(&stored.passkey_json).ok())
        .map(|pk| pk.cred_id().clone())
        .collect();
    let exclude = if exclude_ids.is_empty() {
        None
    } else {
        Some(exclude_ids)
    };
    let (ccr, reg_state) = match passkeys_svc
        .webauthn
        .start_passkey_registration(user_uuid, "mxr", "mxr mail", exclude)
    {
        Ok(pair) => pair,
        Err(_) => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "webauthn_error",
                "Could not start passkey registration",
            );
        }
    };
    let Ok(mut options) = serde_json::to_value(&ccr.public_key) else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "serialize_error",
            "Could not prepare passkey registration options",
        );
    };
    if let Some(obj) = options.as_object_mut() {
        let sel = obj
            .entry("authenticatorSelection")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(sel_obj) = sel.as_object_mut() {
            sel_obj.insert("residentKey".into(), serde_json::json!("required"));
            sel_obj.insert("requireResidentKey".into(), serde_json::json!(true));
        }
    }
    let now = chrono::Utc::now().timestamp();
    let ceremony_id = passkeys_svc.insert_reg(reg_state, user_id_b64.clone(), now);
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        Json(RemotePasskeyStartResponse {
            ceremony_id,
            rp_id: passkeys_svc.rp_id().into(),
            user_id: user_id_b64,
            options,
        }),
    )
        .into_response()
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct PasskeyRegisterFinish {
    ceremony_id: String,
    #[serde(default)]
    name: Option<String>,
    #[schema(value_type = std::collections::HashMap<String, serde_json::Value>)]
    credential: RegisterPublicKeyCredential,
}

pub(crate) async fn passkey_register_finish(
    State(state): State<Arc<BrowserState>>,
    headers: HeaderMap,
    Json(body): Json<PasskeyRegisterFinish>,
) -> Response {
    if let Err(err) = require_enroller(&state.authority_client).await {
        return *err;
    }
    let Some(passkeys_svc) = &state.passkeys else {
        return json_error(StatusCode::NOT_FOUND, "not_found", "Passkeys unavailable");
    };
    let now = chrono::Utc::now().timestamp();
    let Some((reg_state, user_id)) = passkeys_svc.take_reg(&body.ceremony_id, now) else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "expired_challenge",
            "Passkey registration expired. Try again.",
        );
    };
    let passkey = match passkeys_svc
        .webauthn
        .finish_passkey_registration(&body.credential, &reg_state)
    {
        Ok(pk) => pk,
        Err(_) => {
            return json_error(
                StatusCode::BAD_REQUEST,
                "registration_failed",
                "Passkey verification failed",
            );
        }
    };
    let credential_id = b64url(passkey.cred_id().as_ref());
    let aaguid = extract_aaguid(&body.credential);
    let (device_type, backed_up, transports) = passkey_metadata(&passkey);
    let default_name = if aaguid != "00000000-0000-0000-0000-000000000000" {
        known_aaguid_name(&aaguid)
            .map_or_else(|| device_name_from_headers(&headers, None), str::to_string)
    } else {
        device_name_from_headers(&headers, None)
    };
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(default_name, str::to_string);
    let Ok(passkey_json) = serde_json::to_string(&passkey) else {
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "serialize_error",
            "Could not serialize passkey",
        );
    };
    let record = RemotePasskeyRecord {
        credential_id,
        user_id,
        name,
        aaguid,
        device_type,
        backed_up,
        transports,
        created_at: now,
        last_used_at: None,
    };
    match state
        .authority_client
        .call_authority(RemoteRequest::RegisterPasskey {
            record,
            passkey_json,
        })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::PasskeyRecord { passkey },
        }) => (
            StatusCode::CREATED,
            [(header::CACHE_CONTROL, "no-store")],
            Json(RemotePasskeyResponse { passkey }),
        )
            .into_response(),
        Err(status) => json_error(status, "register_failed", "Could not save passkey"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct RenamePasskeyBody {
    name: String,
}

pub(crate) async fn passkey_rename(
    State(state): State<Arc<BrowserState>>,
    Path(credential_id): Path<String>,
    Json(body): Json<RenamePasskeyBody>,
) -> Response {
    if let Err(err) = require_enroller(&state.authority_client).await {
        return *err;
    }
    match state
        .authority_client
        .call_authority(RemoteRequest::RenamePasskey {
            credential_id,
            name: body.name,
        })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::PasskeyRecord { passkey },
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(RemotePasskeyResponse { passkey }),
        )
            .into_response(),
        Err(status) => json_error(status, "rename_failed", "Could not rename passkey"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn passkey_delete(
    State(state): State<Arc<BrowserState>>,
    Path(credential_id): Path<String>,
) -> Response {
    let actor = match access_actor(&state.authority_client).await {
        Ok(actor) => actor,
        Err(err) => return *err,
    };
    match access_call(
        &state,
        &actor,
        RemoteRequest::DeletePasskey { credential_id },
    )
    .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Deleted,
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({ "ok": true })),
        )
            .into_response(),
        Err(failure) => failure.respond("delete_failed", "Could not delete passkey"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn issue_qr(State(state): State<Arc<BrowserState>>) -> Response {
    let owner = match require_enroller(&state.authority_client).await {
        Ok(name) => name,
        Err(err) => return *err,
    };
    match state
        .authority_client
        .call_authority(RemoteRequest::IssueQrTicket { created_by: owner })
        .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::QrTicket { ticket, expires_at },
        }) => {
            let url = format!("{}/#mxr-ticket={}", state.origin, ticket.expose());
            let Ok(svg) = render_qr_svg(&url) else {
                return json_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "qr_error",
                    "Could not generate QR code",
                );
            };
            (
                StatusCode::OK,
                [(header::CACHE_CONTROL, "no-store")],
                Json(RemoteQrTicketResponse {
                    url,
                    svg,
                    expires_at,
                }),
            )
                .into_response()
        }
        Err(status) => json_error(status, "qr_failed", "Could not create QR sign-in link"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn approve_browser(
    State(state): State<Arc<BrowserState>>,
    Path(request_id): Path<String>,
) -> Response {
    let actor = match access_actor(&state.authority_client).await {
        Ok(actor) => actor,
        Err(err) => return *err,
    };
    let owner = match &actor {
        AccessActor::Owner(name) => name.clone(),
        AccessActor::Device(client) => client.name.clone(),
    };
    match access_call(
        &state,
        &actor,
        RemoteRequest::ApproveBrowserApproval {
            request_id,
            approved_by: owner,
        },
    )
    .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::BrowserApproval { approval },
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(RemoteBrowserApprovalResponse { approval }),
        )
            .into_response(),
        Err(failure) => failure.respond(
            "approve_failed",
            "Approval request expired or was already handled",
        ),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn reject_browser(
    State(state): State<Arc<BrowserState>>,
    Path(request_id): Path<String>,
) -> Response {
    let actor = match access_actor(&state.authority_client).await {
        Ok(actor) => actor,
        Err(err) => return *err,
    };
    match access_call(
        &state,
        &actor,
        RemoteRequest::RejectBrowserApproval { request_id },
    )
    .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Deleted,
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({ "ok": true })),
        )
            .into_response(),
        Err(failure) => failure.respond("reject_failed", "Could not reject request"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn approve_device_pairing(
    State(state): State<Arc<BrowserState>>,
    Path(request_id): Path<String>,
) -> Response {
    let actor = match access_actor(&state.authority_client).await {
        Ok(actor) => actor,
        Err(err) => return *err,
    };
    match access_call(
        &state,
        &actor,
        RemoteRequest::ApprovePairing {
            request_id,
            dry_run: false,
        },
    )
    .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Pairing { pairing, .. },
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(RemoteDevicePairingResponse { pairing }),
        )
            .into_response(),
        Err(failure) => failure.respond(
            "approve_failed",
            "Device pairing expired or was already handled",
        ),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn reject_device_pairing(
    State(state): State<Arc<BrowserState>>,
    Path(request_id): Path<String>,
) -> Response {
    let actor = match access_actor(&state.authority_client).await {
        Ok(actor) => actor,
        Err(err) => return *err,
    };
    match access_call(&state, &actor, RemoteRequest::RejectPairing { request_id }).await {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Deleted,
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({ "ok": true })),
        )
            .into_response(),
        Err(failure) => failure.respond("reject_failed", "Could not reject device pairing"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn revoke_device_client(
    State(state): State<Arc<BrowserState>>,
    Path(client_id): Path<String>,
) -> Response {
    let actor = match access_actor(&state.authority_client).await {
        Ok(actor) => actor,
        Err(err) => return *err,
    };
    match access_call(
        &state,
        &actor,
        RemoteRequest::RevokeClient {
            client_id,
            dry_run: false,
        },
    )
    .await
    {
        Ok(ResponseData::RemoteAuthority {
            response: RemoteResponse::Client { client, .. },
        }) => (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Json(RemoteDeviceClientResponse { client }),
        )
            .into_response(),
        Err(failure) => failure.respond("revoke_failed", "Could not revoke device"),
        _ => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "unexpected_response",
            "Unexpected response from mail host",
        ),
    }
}

pub(crate) async fn sign_out(State(state): State<Arc<BrowserState>>) -> Response {
    let Some(proof) = remote_browser::proof() else {
        return json_error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Browser sign-in required",
        );
    };
    if proof.kind != remote_browser::ProofKind::BrowserCookie {
        return json_error(
            StatusCode::FORBIDDEN,
            "browser_only",
            "Sign out is only supported for browser cookie sessions",
        );
    }
    if let Err(status) = state
        .authority_client
        .call_authority(RemoteRequest::RevokeBrowserSession {
            session_id: proof.id.clone(),
            mail_secret: proof.secret.clone(),
        })
        .await
    {
        return json_error(status, "sign_out_failed", "Could not end browser session");
    }
    state
        .authority_client
        .invalidate_client(&proof.id, &proof.secret);
    let mut response = (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static(
            "__Host-mxr-session=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0",
        ),
    );
    response.headers_mut().insert(
        header::HeaderName::from_static("clear-site-data"),
        HeaderValue::from_static("\"cache\", \"storage\""),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub(crate) fn signin_css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        include_str!("remote_signin.css"),
    )
        .into_response()
}

pub(crate) fn signin_js() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        include_str!("remote_signin.js"),
    )
        .into_response()
}

#[cfg(test)]
mod tests;

use crate::remote_browser;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use base64::Engine;
use mxr_client::IpcConnection;
use mxr_protocol::{ClientKind, DaemonEvent, IpcPayload};
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_DEVICES: usize = 64;
const JWT_REFRESH_SECONDS: u64 = 45 * 60;
const APNS_PROD_HOST: &str = "https://api.push.apple.com";
const APNS_SANDBOX_HOST: &str = "https://api.sandbox.push.apple.com";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct RegisteredPushDevice {
    pub client_id: String,
    pub device_token: String,
    pub bundle_id: String,
    pub sandbox: bool,
    pub updated_at: i64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RegisterPushRequest {
    pub device_token: String,
    pub bundle_id: String,
    #[serde(default)]
    pub sandbox: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct UnregisterPushQuery {
    pub device_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PushNotificationPayload {
    pub title: String,
    pub body: String,
    pub thread_id: Option<String>,
    pub deep_link: String,
}

impl PushNotificationPayload {
    pub(crate) fn to_apns_json(&self) -> Value {
        let mut aps = serde_json::Map::new();
        aps.insert(
            "alert".to_owned(),
            json!({
                "title": self.title,
                "body": self.body,
            }),
        );
        aps.insert("sound".to_owned(), json!("default"));
        if let Some(thread_id) = &self.thread_id {
            aps.insert("thread-id".to_owned(), json!(thread_id));
        }
        json!({
            "aps": Value::Object(aps),
            "deep_link": self.deep_link,
        })
    }
}

struct CachedJwt {
    token: String,
    created_at: Instant,
}

struct ApnsSigner {
    key_id: String,
    team_id: String,
    topic_override: Option<String>,
    key_pair: EcdsaKeyPair,
    rng: SystemRandom,
    cached: Mutex<Option<CachedJwt>>,
}

impl ApnsSigner {
    fn from_env() -> Option<Self> {
        let key_path = std::env::var("MXR_APNS_KEY_PATH").ok()?;
        let key_id = std::env::var("MXR_APNS_KEY_ID").ok()?;
        let team_id = std::env::var("MXR_APNS_TEAM_ID").ok()?;
        let topic_override = std::env::var("MXR_APNS_TOPIC")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let pem = match std::fs::read_to_string(&key_path) {
            Ok(text) => text,
            Err(error) => {
                tracing::warn!(%error, %key_path, "failed to read APNs private key");
                return None;
            }
        };
        match Self::from_pem(&pem, key_id.trim(), team_id.trim(), topic_override) {
            Ok(signer) => Some(signer),
            Err(error) => {
                tracing::warn!(%error, "invalid APNs private key");
                None
            }
        }
    }

    fn from_pem(
        pem: &str,
        key_id: &str,
        team_id: &str,
        topic_override: Option<String>,
    ) -> Result<Self, String> {
        if key_id.is_empty() || team_id.is_empty() {
            return Err("APNs key_id and team_id must be non-empty".to_owned());
        }
        let body: String = pem
            .lines()
            .filter(|line| !line.trim().starts_with("-----"))
            .map(str::trim)
            .collect();
        let der = base64::engine::general_purpose::STANDARD
            .decode(body.as_bytes())
            .map_err(|error| format!("decode APNs PEM: {error}"))?;
        let rng = SystemRandom::new();
        let key_pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng)
            .map_err(|error| format!("parse APNs PKCS8 key: {error}"))?;
        Ok(Self {
            key_id: key_id.to_owned(),
            team_id: team_id.to_owned(),
            topic_override,
            key_pair,
            rng,
            cached: Mutex::new(None),
        })
    }

    fn bearer_jwt(&self) -> Result<String, String> {
        let mut guard = self
            .cached
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = guard.as_ref() {
            if entry.created_at.elapsed() < Duration::from_secs(JWT_REFRESH_SECONDS) {
                return Ok(entry.token.clone());
            }
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let token = self.sign_jwt(now)?;
        *guard = Some(CachedJwt {
            token: token.clone(),
            created_at: Instant::now(),
        });
        Ok(token)
    }

    fn sign_jwt(&self, issued_at: u64) -> Result<String, String> {
        let header_json = json!({
            "alg": "ES256",
            "kid": self.key_id,
        })
        .to_string();
        let claims_json = json!({
            "iss": self.team_id,
            "iat": issued_at,
        })
        .to_string();
        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let encoded_header = engine.encode(header_json.as_bytes());
        let encoded_claims = engine.encode(claims_json.as_bytes());
        let signing_input = format!("{encoded_header}.{encoded_claims}");
        let signature = self
            .key_pair
            .sign(&self.rng, signing_input.as_bytes())
            .map_err(|_| "sign APNs JWT".to_owned())?;
        let encoded_sig = engine.encode(signature.as_ref());
        Ok(format!("{signing_input}.{encoded_sig}"))
    }
}

pub(crate) struct RemotePushService {
    store_path: PathBuf,
    devices: RwLock<Vec<RegisteredPushDevice>>,
    signer: Option<ApnsSigner>,
    http: reqwest::Client,
}

impl RemotePushService {
    pub(crate) fn new(socket_path: &Path) -> Arc<Self> {
        let store_path = std::env::var("MXR_APNS_DEVICES_PATH")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .map_or_else(
                || {
                    socket_path
                        .parent()
                        .unwrap_or_else(|| Path::new("."))
                        .join("remote-push-devices.json")
                },
                PathBuf::from,
            );
        let existing = load_devices(&store_path);
        let signer = ApnsSigner::from_env();
        if let Some(active) = signer.as_ref() {
            tracing::info!(
                key_id = %active.key_id,
                team_id = %active.team_id,
                devices = existing.len(),
                store = %store_path.display(),
                "APNs push dispatcher enabled"
            );
        }
        let service = Arc::new(Self {
            store_path,
            devices: RwLock::new(existing),
            signer,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        });
        if service.signer.is_some() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let runner = Arc::clone(&service);
                let socket = socket_path.to_path_buf();
                handle.spawn(async move {
                    runner.run_event_loop(socket).await;
                });
            }
        }
        service
    }

    pub(crate) fn apns_configured(&self) -> bool {
        self.signer.is_some()
    }

    pub(crate) fn register(
        &self,
        client_id: &str,
        device_token: &str,
        bundle_id: &str,
        sandbox: bool,
    ) -> Result<(), StatusCode> {
        let normalized = device_token.trim().to_ascii_lowercase();
        let trimmed_bundle = bundle_id.trim();
        if !valid_device_token(&normalized) || !valid_bundle_id(trimmed_bundle) {
            return Err(StatusCode::BAD_REQUEST);
        }
        let now = chrono::Utc::now().timestamp();
        let snapshot = {
            let mut list = self
                .devices
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            list.retain(|entry| entry.device_token != normalized);
            list.push(RegisteredPushDevice {
                client_id: client_id.to_owned(),
                device_token: normalized,
                bundle_id: trimmed_bundle.to_owned(),
                sandbox,
                updated_at: now,
            });
            if list.len() > MAX_DEVICES {
                list.sort_by_key(|entry| entry.updated_at);
                let drop_count = list.len().saturating_sub(MAX_DEVICES);
                list.drain(0..drop_count);
            }
            list.clone()
        };
        save_devices(&self.store_path, &snapshot);
        Ok(())
    }

    pub(crate) fn unregister(&self, client_id: &str, device_token: Option<&str>) {
        let normalized = device_token.map(|value| value.trim().to_ascii_lowercase());
        let snapshot = {
            let mut list = self
                .devices
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            list.retain(|entry| {
                if entry.client_id != client_id {
                    return true;
                }
                match &normalized {
                    Some(token) if !token.is_empty() => entry.device_token != *token,
                    _ => false,
                }
            });
            list.clone()
        };
        save_devices(&self.store_path, &snapshot);
    }

    fn remove_dead_token(&self, token: &str) {
        let snapshot = {
            let mut list = self
                .devices
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let before = list.len();
            list.retain(|entry| entry.device_token != token);
            if list.len() == before {
                return;
            }
            list.clone()
        };
        save_devices(&self.store_path, &snapshot);
    }

    fn devices_snapshot(&self) -> Vec<RegisteredPushDevice> {
        self.devices
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    async fn run_event_loop(self: Arc<Self>, socket_path: PathBuf) {
        let mut backoff = Duration::from_secs(2);
        loop {
            match IpcConnection::connect(&socket_path, ClientKind::Web).await {
                Ok(mut connection) => {
                    backoff = Duration::from_secs(2);
                    while let Ok(message) = connection.next_event().await {
                        let IpcPayload::Event(event) = message.payload else {
                            continue;
                        };
                        if let Some(payload) = payload_for_event(&event) {
                            self.dispatch_payload(&payload).await;
                        }
                    }
                }
                Err(_) => {
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                }
            }
        }
    }

    async fn dispatch_payload(&self, payload: &PushNotificationPayload) {
        let Some(signer) = self.signer.as_ref() else {
            return;
        };
        let devices = self.devices_snapshot();
        if devices.is_empty() {
            return;
        }
        let jwt = match signer.bearer_jwt() {
            Ok(token) => token,
            Err(error) => {
                tracing::warn!(%error, "APNs JWT signing failed");
                return;
            }
        };
        let body = payload.to_apns_json();
        for device in devices {
            let host = if device.sandbox {
                APNS_SANDBOX_HOST
            } else {
                APNS_PROD_HOST
            };
            let topic = signer
                .topic_override
                .as_deref()
                .unwrap_or(device.bundle_id.as_str());
            let url = format!("{host}/3/device/{}", device.device_token);
            let response = self
                .http
                .post(&url)
                .header("authorization", format!("bearer {jwt}"))
                .header("apns-topic", topic)
                .header("apns-push-type", "alert")
                .header("apns-priority", "10")
                .json(&body)
                .send()
                .await;
            match response {
                Ok(resp) if resp.status().is_success() => {
                    tracing::info!(
                        sandbox = device.sandbox,
                        topic = %topic,
                        "APNs notification delivered"
                    );
                }
                Ok(resp)
                    if resp.status() == reqwest::StatusCode::GONE
                        || resp.status() == reqwest::StatusCode::BAD_REQUEST =>
                {
                    let status = resp.status();
                    let detail = resp.text().await.unwrap_or_default();
                    tracing::warn!(%status, %detail, "APNs rejected device token; removing");
                    self.remove_dead_token(&device.device_token);
                }
                Ok(resp) => {
                    let status = resp.status();
                    let detail = resp.text().await.unwrap_or_default();
                    tracing::warn!(%status, %detail, "APNs delivery rejected");
                }
                Err(error) => {
                    tracing::warn!(%error, "APNs delivery failed");
                }
            }
        }
    }
}

pub(crate) async fn register_push(
    State(push): State<Arc<RemotePushService>>,
    Json(body): Json<RegisterPushRequest>,
) -> impl IntoResponse {
    let Some(proof) = remote_browser::proof() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match push.register(&proof.id, &body.device_token, &body.bundle_id, body.sandbox) {
        Ok(()) => {
            tracing::info!(
                client_id = %proof.id,
                bundle_id = %body.bundle_id,
                sandbox = body.sandbox,
                apns_configured = push.apns_configured(),
                "registered APNs push device"
            );
            Json(json!({
                "ok": true,
                "apns_configured": push.apns_configured(),
            }))
            .into_response()
        }
        Err(status) => status.into_response(),
    }
}

pub(crate) async fn unregister_push(
    State(push): State<Arc<RemotePushService>>,
    Query(query): Query<UnregisterPushQuery>,
) -> impl IntoResponse {
    let Some(proof) = remote_browser::proof() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    push.unregister(&proof.id, query.device_token.as_deref());
    Json(json!({ "ok": true })).into_response()
}

pub(crate) fn payload_for_event(event: &DaemonEvent) -> Option<PushNotificationPayload> {
    match event {
        DaemonEvent::NewMessages { envelopes, total } => {
            let count = (*total).max(envelopes.len());
            let first = envelopes.first()?;
            let sender = first
                .from
                .name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(first.from.email.as_str());
            if count == 1 {
                let body = if first.subject.trim().is_empty() {
                    first.snippet.clone()
                } else {
                    first.subject.clone()
                };
                Some(PushNotificationPayload {
                    title: sender.to_owned(),
                    body: if body.trim().is_empty() {
                        "New message".to_owned()
                    } else {
                        body
                    },
                    thread_id: Some(first.thread_id.to_string()),
                    deep_link: format!("mxr://thread/{}", first.thread_id),
                })
            } else {
                Some(PushNotificationPayload {
                    title: format!("{count} new messages"),
                    body: format!("Latest from {sender}: {}", first.subject),
                    thread_id: None,
                    deep_link: "mxr://now".to_owned(),
                })
            }
        }
        DaemonEvent::MessageUnsnoozed { .. } => Some(PushNotificationPayload {
            title: "Snoozed message returned".to_owned(),
            body: "A snoozed conversation is back in your inbox.".to_owned(),
            thread_id: None,
            deep_link: "mxr://now".to_owned(),
        }),
        DaemonEvent::ReminderTriggered { .. } => Some(PushNotificationPayload {
            title: "Waiting for reply".to_owned(),
            body: "A conversation reminder is due.".to_owned(),
            thread_id: None,
            deep_link: "mxr://messages".to_owned(),
        }),
        _ => None,
    }
}

fn valid_device_token(token: &str) -> bool {
    (64..=256).contains(&token.len())
        && token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_bundle_id(bundle_id: &str) -> bool {
    !bundle_id.is_empty()
        && bundle_id.len() <= 160
        && bundle_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn load_devices(path: &Path) -> Vec<RegisteredPushDevice> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<RegisteredPushDevice>>(&raw).ok())
        .unwrap_or_default()
}

fn save_devices(path: &Path, devices: &[RegisteredPushDevice]) {
    let Ok(serialized) = serde_json::to_string_pretty(devices) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, serialized.as_bytes()).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    let _ = std::fs::rename(&tmp, path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{KeyPair, UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};
    use tempfile::tempdir;

    #[test]
    fn registers_deduplicates_persists_and_isolates_clients() {
        let dir = tempdir().unwrap();
        let socket = dir.path().join("mxr.sock");
        let service = RemotePushService::new(&socket);
        let token_a = "a".repeat(64);
        let token_b = "b".repeat(64);

        assert_eq!(
            service.register("client-1", "short", "xyz.planetaryescape.Mxr", false),
            Err(StatusCode::BAD_REQUEST)
        );
        service
            .register(
                "client-1",
                &token_a.to_uppercase(),
                "xyz.planetaryescape.Mxr",
                true,
            )
            .unwrap();
        service
            .register("client-2", &token_b, "xyz.planetaryescape.Mxr", false)
            .unwrap();

        assert_eq!(service.devices_snapshot().len(), 2);

        service.unregister("client-1", Some(&token_b));
        assert_eq!(service.devices_snapshot().len(), 2);

        let reloaded = RemotePushService::new(&socket);
        assert_eq!(reloaded.devices_snapshot().len(), 2);
        assert_eq!(reloaded.devices_snapshot()[0].device_token, token_a);

        reloaded.unregister("client-1", Some(&token_a));
        assert_eq!(reloaded.devices_snapshot().len(), 1);
        assert_eq!(reloaded.devices_snapshot()[0].client_id, "client-2");
    }

    #[test]
    fn signs_verifiable_es256_apns_jwt() {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(pkcs8.as_ref());
        let pem = format!("-----BEGIN PRIVATE KEY-----\n{b64}\n-----END PRIVATE KEY-----\n");

        let signer = ApnsSigner::from_pem(&pem, "KEY1234567", "WAVMJLFY95", None).unwrap();
        let jwt = signer.sign_jwt(1_760_000_000).unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);

        let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let header: Value = serde_json::from_slice(&engine.decode(parts[0]).unwrap()).unwrap();
        let claims: Value = serde_json::from_slice(&engine.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(header["alg"], "ES256");
        assert_eq!(header["kid"], "KEY1234567");
        assert_eq!(claims["iss"], "WAVMJLFY95");
        assert_eq!(claims["iat"], 1_760_000_000);

        let signing_input = format!("{}.{}", parts[0], parts[1]);
        let sig_bytes = engine.decode(parts[2]).unwrap();
        let public_key = UnparsedPublicKey::new(
            &ECDSA_P256_SHA256_FIXED,
            signer.key_pair.public_key().as_ref(),
        );
        public_key
            .verify(signing_input.as_bytes(), &sig_bytes)
            .unwrap();
    }

    #[test]
    fn shapes_apns_payload_for_unsnooze_and_reminder() {
        let unsnooze = payload_for_event(&DaemonEvent::MessageUnsnoozed {
            message_id: mxr_core::MessageId::new(),
        })
        .unwrap();
        let json = unsnooze.to_apns_json();
        assert_eq!(json["aps"]["sound"], "default");
        assert_eq!(json["deep_link"], "mxr://now");

        let reminder = payload_for_event(&DaemonEvent::ReminderTriggered {
            sent_message_id: mxr_core::MessageId::new(),
        })
        .unwrap();
        assert_eq!(reminder.deep_link, "mxr://messages");
    }
}

use crate::remote_browser;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use base64::Engine;
use mxr_client::IpcConnection;
use mxr_core::{asks::AskAnswer, types::MessageFlags, Envelope, MessageId, ThreadId};
use mxr_protocol::{
    ClientKind, DaemonEvent, IpcPayload, ModeKindData, OneTimeCodeData, Request, ResponseData,
    ThreadModesData,
};
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_DEVICES: usize = 64;
const JWT_REFRESH_SECONDS: u64 = 45 * 60;
const APNS_PROD_HOST: &str = "https://api.push.apple.com";
const APNS_SANDBOX_HOST: &str = "https://api.sandbox.push.apple.com";

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PushNotificationPreferences {
    #[serde(default = "default_true")]
    pub people: bool,
    #[serde(default = "default_true")]
    pub todos: bool,
    #[serde(default = "default_true")]
    pub important: bool,
    #[serde(default)]
    pub codes: bool,
    #[serde(default)]
    pub updates: bool,
    #[serde(default)]
    pub reading: bool,
    #[serde(default)]
    pub other_mail: bool,
}

impl Default for PushNotificationPreferences {
    fn default() -> Self {
        Self {
            people: true,
            todos: true,
            important: true,
            codes: false,
            updates: false,
            reading: false,
            other_mail: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct RegisteredPushDevice {
    pub client_id: String,
    pub device_token: String,
    pub bundle_id: String,
    pub sandbox: bool,
    pub updated_at: i64,
    #[serde(default)]
    pub preferences: PushNotificationPreferences,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RegisterPushRequest {
    pub device_token: String,
    pub bundle_id: String,
    #[serde(default)]
    pub sandbox: bool,
    #[serde(default)]
    pub preferences: Option<PushNotificationPreferences>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PushPreferencesQuery {
    pub device_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct UpdatePushPreferencesRequest {
    #[serde(default)]
    pub device_token: Option<String>,
    pub preferences: PushNotificationPreferences,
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
    notified_messages: std::sync::Mutex<std::collections::HashSet<(String, MessageId)>>,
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
            notified_messages: std::sync::Mutex::new(std::collections::HashSet::new()),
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
        preferences: Option<PushNotificationPreferences>,
    ) -> Result<PushNotificationPreferences, StatusCode> {
        let normalized = device_token.trim().to_ascii_lowercase();
        let trimmed_bundle = bundle_id.trim();
        if !valid_device_token(&normalized) || !valid_bundle_id(trimmed_bundle) {
            return Err(StatusCode::BAD_REQUEST);
        }
        let now = chrono::Utc::now().timestamp();
        let (effective_prefs, snapshot) = {
            let mut list = self
                .devices
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let existing_prefs = list
                .iter()
                .find(|entry| entry.device_token == normalized && entry.client_id == client_id)
                .map(|entry| entry.preferences.clone());
            let resolved_prefs = preferences.or(existing_prefs).unwrap_or_default();
            list.retain(|entry| entry.device_token != normalized);
            list.push(RegisteredPushDevice {
                client_id: client_id.to_owned(),
                device_token: normalized,
                bundle_id: trimmed_bundle.to_owned(),
                sandbox,
                updated_at: now,
                preferences: resolved_prefs.clone(),
            });
            if list.len() > MAX_DEVICES {
                list.sort_by_key(|entry| entry.updated_at);
                let drop_count = list.len().saturating_sub(MAX_DEVICES);
                list.drain(0..drop_count);
            }
            (resolved_prefs, list.clone())
        };
        save_devices(&self.store_path, &snapshot);
        Ok(effective_prefs)
    }

    pub(crate) fn preferences_for_client(
        &self,
        client_id: &str,
        device_token: Option<&str>,
    ) -> PushNotificationPreferences {
        let normalized = device_token.map(|value| value.trim().to_ascii_lowercase());
        let list = self
            .devices
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let matched = match normalized.as_deref().filter(|token| !token.is_empty()) {
            Some(token) => list
                .iter()
                .find(|entry| entry.client_id == client_id && entry.device_token == token),
            None => list
                .iter()
                .filter(|entry| entry.client_id == client_id)
                .max_by_key(|entry| entry.updated_at),
        };
        matched
            .map(|entry| entry.preferences.clone())
            .unwrap_or_default()
    }

    pub(crate) fn update_preferences(
        &self,
        client_id: &str,
        device_token: Option<&str>,
        preferences: PushNotificationPreferences,
    ) -> PushNotificationPreferences {
        let normalized = device_token.map(|value| value.trim().to_ascii_lowercase());
        let now = chrono::Utc::now().timestamp();
        let (changed, snapshot) = {
            let mut list = self
                .devices
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut changed = false;
            for entry in list.iter_mut() {
                if entry.client_id != client_id {
                    continue;
                }
                let token_matches = match normalized.as_deref().filter(|token| !token.is_empty()) {
                    Some(token) => entry.device_token == token,
                    None => true,
                };
                if token_matches {
                    entry.preferences = preferences.clone();
                    entry.updated_at = now;
                    changed = true;
                }
            }
            (changed, list.clone())
        };
        if changed {
            save_devices(&self.store_path, &snapshot);
        }
        preferences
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
                        self.handle_event(&socket_path, &event).await;
                    }
                }
                Err(_) => {
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                }
            }
        }
    }

    fn mark_message_notified(&self, device_token: &str, message_id: &MessageId) -> bool {
        let Ok(mut set) = self.notified_messages.lock() else {
            return true;
        };
        let key = (device_token.to_owned(), message_id.clone());
        if set.contains(&key) {
            return false;
        }
        if set.len() >= 1000 {
            set.clear();
        }
        set.insert(key);
        true
    }

    async fn handle_event(&self, socket_path: &Path, event: &DaemonEvent) {
        let devices = self.devices_snapshot();
        if devices.is_empty() {
            return;
        }
        match event {
            DaemonEvent::NewMessages { envelopes, .. } => {
                let candidates: Vec<&Envelope> = envelopes
                    .iter()
                    .filter(|envelope| is_notifiable_inbound(envelope))
                    .collect();
                if candidates.is_empty() {
                    return;
                }
                let need_codes = devices.iter().any(|device| device.preferences.codes);
                let classified =
                    classify_envelopes_via_ipc(socket_path, &candidates, need_codes).await;
                for device in &devices {
                    if let Some(payload) =
                        payload_for_classified_messages(&classified, &device.preferences)
                    {
                        self.dispatch_to_device(device, &payload).await;
                        for item in &classified {
                            if item.categories.matches(&device.preferences) {
                                self.mark_message_notified(&device.device_token, &item.envelope.id);
                            }
                        }
                    }
                }
            }
            DaemonEvent::ImportantBreakthrough { message_id, .. } => {
                let Some(payload) = payload_for_non_mail_event(event) else {
                    return;
                };
                for device in &devices {
                    if non_mail_event_allowed(event, &device.preferences)
                        && self.mark_message_notified(&device.device_token, message_id)
                    {
                        self.dispatch_to_device(device, &payload).await;
                    }
                }
            }
            DaemonEvent::MessageUnsnoozed { .. } | DaemonEvent::ReminderTriggered { .. } => {
                let Some(payload) = payload_for_non_mail_event(event) else {
                    return;
                };
                for device in &devices {
                    if non_mail_event_allowed(event, &device.preferences) {
                        self.dispatch_to_device(device, &payload).await;
                    }
                }
            }
            _ => {}
        }
    }

    async fn dispatch_to_device(
        &self,
        device: &RegisteredPushDevice,
        payload: &PushNotificationPayload,
    ) {
        let Some(signer) = self.signer.as_ref() else {
            return;
        };
        let jwt = match signer.bearer_jwt() {
            Ok(token) => token,
            Err(error) => {
                tracing::warn!(%error, "APNs JWT signing failed");
                return;
            }
        };
        let body = payload.to_apns_json();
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

pub(crate) async fn register_push(
    State(push): State<Arc<RemotePushService>>,
    Json(body): Json<RegisterPushRequest>,
) -> impl IntoResponse {
    let Some(proof) = remote_browser::proof() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match push.register(
        &proof.id,
        &body.device_token,
        &body.bundle_id,
        body.sandbox,
        body.preferences,
    ) {
        Ok(preferences) => {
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
                "preferences": preferences,
            }))
            .into_response()
        }
        Err(status) => status.into_response(),
    }
}

pub(crate) async fn get_push_preferences(
    State(push): State<Arc<RemotePushService>>,
    Query(query): Query<PushPreferencesQuery>,
) -> impl IntoResponse {
    let Some(proof) = remote_browser::proof() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let preferences = push.preferences_for_client(&proof.id, query.device_token.as_deref());
    Json(json!({
        "preferences": preferences,
        "apns_configured": push.apns_configured(),
    }))
    .into_response()
}

pub(crate) async fn update_push_preferences(
    State(push): State<Arc<RemotePushService>>,
    Json(body): Json<UpdatePushPreferencesRequest>,
) -> impl IntoResponse {
    let Some(proof) = remote_browser::proof() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let preferences =
        push.update_preferences(&proof.id, body.device_token.as_deref(), body.preferences);
    Json(json!({
        "ok": true,
        "preferences": preferences,
    }))
    .into_response()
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PushMessageCategories {
    pub people: bool,
    pub todo: bool,
    pub important: bool,
    pub important_reason: Option<String>,
    pub code: Option<String>,
    pub updates: bool,
    pub reading: bool,
    pub other_mail: bool,
}

impl PushMessageCategories {
    fn matches(&self, prefs: &PushNotificationPreferences) -> bool {
        (self.people && prefs.people)
            || (self.todo && prefs.todos)
            || (self.important && prefs.important)
            || (self.code.is_some() && prefs.codes)
            || (self.updates && prefs.updates)
            || (self.reading && prefs.reading)
            || (self.other_mail && prefs.other_mail)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ClassifiedPushMessage {
    pub envelope: Envelope,
    pub categories: PushMessageCategories,
}

pub(crate) fn is_notifiable_inbound(envelope: &Envelope) -> bool {
    let blocked = MessageFlags::SENT
        | MessageFlags::READ
        | MessageFlags::TRASH
        | MessageFlags::SPAM
        | MessageFlags::DRAFT;
    !envelope.flags.intersects(blocked)
}

async fn classify_envelopes_via_ipc(
    socket_path: &Path,
    envelopes: &[&Envelope],
    fetch_codes: bool,
) -> Vec<ClassifiedPushMessage> {
    let mut thread_ids: Vec<ThreadId> = Vec::new();
    let mut seen_threads: HashSet<ThreadId> = HashSet::new();
    for envelope in envelopes {
        if seen_threads.insert(envelope.thread_id.clone()) {
            thread_ids.push(envelope.thread_id.clone());
        }
    }

    let mut threads_by_id: HashMap<ThreadId, ThreadModesData> = HashMap::new();
    let mut codes_by_msg: HashMap<MessageId, OneTimeCodeData> = HashMap::new();

    if let Ok(mut conn) = IpcConnection::connect(socket_path, ClientKind::Web).await {
        for chunk in thread_ids.chunks(50) {
            if let Ok(ResponseData::ModeMembership { threads }) = conn
                .request(Request::GetModeMembership {
                    message_id: None,
                    thread_id: None,
                    thread_ids: chunk.to_vec(),
                    limit: None,
                })
                .await
            {
                for thread in threads {
                    threads_by_id.insert(thread.thread_id.clone(), thread);
                }
            }
        }
        if fetch_codes {
            if let Ok(ResponseData::OneTimeCodes { codes }) = conn
                .request(Request::ListOneTimeCodes {
                    account_id: None,
                    limit: Some(20),
                })
                .await
            {
                for code in codes {
                    if code.current {
                        codes_by_msg.insert(code.message_id.clone(), code);
                    }
                }
            }
        }
    }

    classify_envelopes(envelopes, &threads_by_id, &codes_by_msg)
}

pub(crate) fn classify_envelopes(
    envelopes: &[&Envelope],
    threads: &HashMap<ThreadId, ThreadModesData>,
    codes: &HashMap<MessageId, OneTimeCodeData>,
) -> Vec<ClassifiedPushMessage> {
    envelopes
        .iter()
        .map(|envelope| {
            let categories = classify_one(
                envelope,
                threads.get(&envelope.thread_id),
                codes.get(&envelope.id),
            );
            ClassifiedPushMessage {
                envelope: (*envelope).clone(),
                categories,
            }
        })
        .collect()
}

fn classify_one(
    envelope: &Envelope,
    thread: Option<&ThreadModesData>,
    code: Option<&OneTimeCodeData>,
) -> PushMessageCategories {
    let mut out = PushMessageCategories {
        code: code.map(|entry| entry.code.clone()),
        ..Default::default()
    };

    let Some(thread) = thread else {
        if out.code.is_none() {
            out.other_mail = true;
        }
        return out;
    };

    let assessment = thread
        .assessments
        .iter()
        .find(|item| item.message_id == envelope.id);
    let ask = thread
        .asks
        .iter()
        .find(|item| item.message_id == envelope.id);

    if ask.is_some_and(|summary| summary.units.iter().any(|u| u.answer == AskAnswer::AsksYou))
        || thread
            .modes
            .iter()
            .any(|m| m.mode == ModeKindData::Todo && !m.todo_ids.is_empty())
    {
        out.todo = true;
    }

    if let Some(imp) = thread
        .importance
        .as_ref()
        .filter(|imp| imp.breakthrough && imp.message_id == envelope.id)
    {
        out.important = true;
        out.important_reason = Some(imp.reason.clone());
    }

    if let Some(assessment) = assessment {
        apply_home_label(&assessment.home, &assessment.who, &mut out);
        if let Some(second) = assessment.also.as_ref() {
            apply_home_label(&second.home, &assessment.who, &mut out);
        }
    } else {
        for mode in &thread.modes {
            match mode.mode {
                ModeKindData::Messages => out.people = true,
                ModeKindData::Todo => out.todo = true,
                ModeKindData::Updates => out.updates = true,
                ModeKindData::Reading => out.reading = true,
                ModeKindData::Archive => out.other_mail = true,
            }
        }
    }

    if !out.people && !out.todo && out.code.is_none() && !out.updates && !out.reading {
        out.other_mail = true;
    }
    out
}

fn apply_home_label(home: &str, who: &str, out: &mut PushMessageCategories) {
    match home {
        "messages" if who != "screened_out" => out.people = true,
        "todos" | "todo" => out.todo = true,
        "updates" | "notices" => out.updates = true,
        "reading" | "newsletters" => out.reading = true,
        _ => out.other_mail = true,
    }
}

pub(crate) fn payload_for_classified_messages(
    messages: &[ClassifiedPushMessage],
    prefs: &PushNotificationPreferences,
) -> Option<PushNotificationPayload> {
    let matched: Vec<&ClassifiedPushMessage> = messages
        .iter()
        .filter(|item| item.categories.matches(prefs))
        .collect();
    let first = matched.first()?;
    let sender = first
        .envelope
        .from
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(first.envelope.from.email.as_str());

    if matched.len() == 1 {
        if prefs.codes {
            if let Some(code) = first.categories.code.as_deref() {
                return Some(PushNotificationPayload {
                    title: format!("{sender} sign-in code"),
                    body: code.to_owned(),
                    thread_id: Some(first.envelope.thread_id.to_string()),
                    deep_link: "mxr://now".to_owned(),
                });
            }
        }
        let body = if first.envelope.subject.trim().is_empty() {
            first.envelope.snippet.clone()
        } else {
            first.envelope.subject.clone()
        };
        let matched_by_important_only = first.categories.important
            && prefs.important
            && !(first.categories.people && prefs.people)
            && !(first.categories.todo && prefs.todos);
        if matched_by_important_only {
            let reason = first
                .categories
                .important_reason
                .as_deref()
                .map(str::trim)
                .filter(|r| !r.is_empty());
            let important_body = match (body.trim().is_empty(), reason) {
                (false, Some(why)) if !body.eq_ignore_ascii_case(why) => {
                    format!("{body} · {why}")
                }
                (false, _) => body,
                (true, Some(why)) => why.to_owned(),
                (true, None) => "Important email".to_owned(),
            };
            return Some(PushNotificationPayload {
                title: format!("Important: {sender}"),
                body: important_body,
                thread_id: Some(first.envelope.thread_id.to_string()),
                deep_link: format!("mxr://thread/{}", first.envelope.thread_id),
            });
        }
        let matched_by_todo_only =
            first.categories.todo && prefs.todos && !(first.categories.people && prefs.people);
        if matched_by_todo_only {
            return Some(PushNotificationPayload {
                title: format!("To-do from {sender}"),
                body: if body.trim().is_empty() {
                    "New to-do".to_owned()
                } else {
                    body
                },
                thread_id: Some(first.envelope.thread_id.to_string()),
                deep_link: "mxr://todos".to_owned(),
            });
        }
        return Some(PushNotificationPayload {
            title: sender.to_owned(),
            body: if body.trim().is_empty() {
                "New message".to_owned()
            } else {
                body
            },
            thread_id: Some(first.envelope.thread_id.to_string()),
            deep_link: format!("mxr://thread/{}", first.envelope.thread_id),
        });
    }

    let preview = if !first.envelope.subject.trim().is_empty() {
        first.envelope.subject.trim()
    } else {
        first.envelope.snippet.trim()
    };
    let latest_body = if preview.is_empty() {
        format!("Latest from {sender}")
    } else {
        format!("Latest from {sender}: {preview}")
    };
    let all_todo_only = matched.iter().all(|item| {
        item.categories.todo && prefs.todos && !(item.categories.people && prefs.people)
    });
    if all_todo_only {
        Some(PushNotificationPayload {
            title: format!("{} new to-dos", matched.len()),
            body: latest_body,
            thread_id: None,
            deep_link: "mxr://todos".to_owned(),
        })
    } else {
        Some(PushNotificationPayload {
            title: format!("{} new messages", matched.len()),
            body: latest_body,
            thread_id: None,
            deep_link: "mxr://now".to_owned(),
        })
    }
}

pub(crate) fn non_mail_event_allowed(
    event: &DaemonEvent,
    prefs: &PushNotificationPreferences,
) -> bool {
    match event {
        DaemonEvent::ReminderTriggered { .. } => prefs.people,
        DaemonEvent::MessageUnsnoozed { .. } => prefs.people || prefs.todos,
        DaemonEvent::ImportantBreakthrough { .. } => prefs.important,
        _ => false,
    }
}

pub(crate) fn payload_for_non_mail_event(event: &DaemonEvent) -> Option<PushNotificationPayload> {
    match event {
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
        DaemonEvent::ImportantBreakthrough {
            thread_id,
            sender_name,
            sender_email,
            subject,
            reason,
            ..
        } => {
            let sender = sender_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(sender_email.as_str());
            let trimmed_subject = subject.trim();
            let trimmed_reason = reason.trim();
            let body = match (trimmed_subject.is_empty(), trimmed_reason.is_empty()) {
                (false, false) if !trimmed_subject.eq_ignore_ascii_case(trimmed_reason) => {
                    format!("{trimmed_subject} · {trimmed_reason}")
                }
                (false, _) => trimmed_subject.to_owned(),
                (true, false) => trimmed_reason.to_owned(),
                (true, true) => "Important email".to_owned(),
            };
            Some(PushNotificationPayload {
                title: format!("Important: {sender}"),
                body,
                thread_id: Some(thread_id.to_string()),
                deep_link: format!("mxr://thread/{thread_id}"),
            })
        }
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
            service.register("client-1", "short", "xyz.planetaryescape.Mxr", false, None,),
            Err(StatusCode::BAD_REQUEST)
        );
        let default_prefs = service
            .register(
                "client-1",
                &token_a.to_uppercase(),
                "xyz.planetaryescape.Mxr",
                true,
                None,
            )
            .unwrap();
        assert_eq!(default_prefs, PushNotificationPreferences::default());
        assert!(default_prefs.people);
        assert!(default_prefs.todos);
        assert!(default_prefs.important);
        assert!(!default_prefs.codes);
        assert!(!default_prefs.updates);
        assert!(!default_prefs.reading);
        assert!(!default_prefs.other_mail);

        let updated = PushNotificationPreferences {
            updates: true,
            ..PushNotificationPreferences::default()
        };
        service.update_preferences("client-1", Some(&token_a), updated.clone());
        assert_eq!(
            service.preferences_for_client("client-1", Some(&token_a)),
            updated
        );
        let preserved = service
            .register("client-1", &token_a, "xyz.planetaryescape.Mxr", true, None)
            .unwrap();
        assert_eq!(preserved, updated);

        service
            .register("client-2", &token_b, "xyz.planetaryescape.Mxr", false, None)
            .unwrap();

        assert_eq!(service.devices_snapshot().len(), 2);

        service.unregister("client-1", Some(&token_b));
        assert_eq!(service.devices_snapshot().len(), 2);

        let reloaded = RemotePushService::new(&socket);
        assert_eq!(reloaded.devices_snapshot().len(), 2);
        assert_eq!(reloaded.devices_snapshot()[0].device_token, token_a);
        assert_eq!(reloaded.devices_snapshot()[0].preferences, updated);

        reloaded.unregister("client-1", Some(&token_a));
        assert_eq!(reloaded.devices_snapshot().len(), 1);
        assert_eq!(reloaded.devices_snapshot()[0].client_id, "client-2");
    }

    #[test]
    fn loads_legacy_device_file_with_quiet_default_preferences() {
        let dir = tempdir().unwrap();
        let socket = dir.path().join("mxr.sock");
        let devices_path = dir.path().join("remote-push-devices.json");
        let token = "c".repeat(64);
        std::fs::write(
            &devices_path,
            serde_json::to_vec(&json!([{
                "client_id": "legacy-phone",
                "device_token": token,
                "bundle_id": "xyz.planetaryescape.Mxr",
                "sandbox": false,
                "updated_at": 1_760_000_000
            }]))
            .unwrap(),
        )
        .unwrap();

        let service = RemotePushService::new(&socket);
        let prefs = service.preferences_for_client("legacy-phone", Some(&token));
        assert_eq!(prefs, PushNotificationPreferences::default());
        assert!(prefs.people && prefs.todos && prefs.important);
        assert!(!prefs.codes && !prefs.updates && !prefs.reading && !prefs.other_mail);
    }

    #[test]
    fn filters_new_messages_by_device_preferences_and_skips_sent_or_read() {
        fn test_envelope(sender: &str, subject: &str, flags: MessageFlags) -> Envelope {
            Envelope {
                id: MessageId::new(),
                account_id: mxr_core::AccountId::new(),
                provider_id: format!("p-{}", uuid::Uuid::now_v7()),
                thread_id: ThreadId::new(),
                message_id_header: None,
                in_reply_to: None,
                references: vec![],
                from: mxr_core::Address {
                    name: Some(sender.into()),
                    email: format!("{}@example.com", sender.to_ascii_lowercase()),
                },
                to: vec![],
                cc: vec![],
                bcc: vec![],
                subject: subject.into(),
                date: chrono::Utc::now(),
                flags,
                snippet: subject.into(),
                has_attachments: false,
                size_bytes: 128,
                unsubscribe: mxr_core::UnsubscribeMethod::None,
                link_count: 0,
                body_word_count: 10,
                label_provider_ids: vec![],
                keywords: Default::default(),
            }
        }

        let sent = test_envelope("Me", "Sent note", MessageFlags::SENT);
        let read = test_envelope("Dumi", "Already read", MessageFlags::READ);
        let person = test_envelope("Dumi", "API link reminder", MessageFlags::empty());
        let newsletter = test_envelope("Substack", "Weekly digest", MessageFlags::empty());
        let update_todo = test_envelope("Billing", "Invoice due Friday", MessageFlags::empty());
        let plain_update = test_envelope("GitLab", "Pipeline succeeded", MessageFlags::empty());

        assert!(!is_notifiable_inbound(&sent));
        assert!(!is_notifiable_inbound(&read));
        assert!(is_notifiable_inbound(&person));

        let classified = vec![
            ClassifiedPushMessage {
                envelope: newsletter.clone(),
                categories: PushMessageCategories {
                    reading: true,
                    ..Default::default()
                },
            },
            ClassifiedPushMessage {
                envelope: plain_update.clone(),
                categories: PushMessageCategories {
                    updates: true,
                    ..Default::default()
                },
            },
        ];
        let defaults = PushNotificationPreferences::default();
        assert_eq!(
            payload_for_classified_messages(&classified, &defaults),
            None
        );

        let updates_on = PushNotificationPreferences {
            updates: true,
            ..defaults.clone()
        };
        let update_payload = payload_for_classified_messages(&classified, &updates_on).unwrap();
        assert_eq!(update_payload.title, "GitLab");

        let person_msg = vec![ClassifiedPushMessage {
            envelope: person.clone(),
            categories: PushMessageCategories {
                people: true,
                ..Default::default()
            },
        }];
        let person_payload = payload_for_classified_messages(&person_msg, &defaults).unwrap();
        assert_eq!(person_payload.title, "Dumi");
        assert_eq!(
            person_payload.deep_link,
            format!("mxr://thread/{}", person.thread_id)
        );

        let todo_msg = vec![ClassifiedPushMessage {
            envelope: update_todo.clone(),
            categories: PushMessageCategories {
                updates: true,
                todo: true,
                ..Default::default()
            },
        }];
        let todo_payload = payload_for_classified_messages(&todo_msg, &defaults).unwrap();
        assert_eq!(todo_payload.title, "To-do from Billing");
        assert_eq!(todo_payload.deep_link, "mxr://todos");

        let flight = test_envelope("Lufthansa", "Flight LH402 cancelled", MessageFlags::empty());
        let breakthrough_msg = vec![ClassifiedPushMessage {
            envelope: flight.clone(),
            categories: PushMessageCategories {
                updates: true,
                important: true,
                important_reason: Some("Flight cancellation needs rebooking".into()),
                ..Default::default()
            },
        }];
        let important_payload =
            payload_for_classified_messages(&breakthrough_msg, &defaults).unwrap();
        assert_eq!(important_payload.title, "Important: Lufthansa");
        assert!(important_payload
            .body
            .contains("Flight cancellation needs rebooking"));
        assert_eq!(
            important_payload.deep_link,
            format!("mxr://thread/{}", flight.thread_id)
        );

        let muted_important = PushNotificationPreferences {
            important: false,
            ..defaults.clone()
        };
        assert_eq!(
            payload_for_classified_messages(&breakthrough_msg, &muted_important),
            None
        );

        let muted_all = PushNotificationPreferences {
            people: false,
            todos: false,
            important: false,
            ..defaults
        };
        assert_eq!(
            payload_for_classified_messages(&person_msg, &muted_all),
            None
        );
        assert_eq!(payload_for_classified_messages(&todo_msg, &muted_all), None);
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
        let unsnooze_event = DaemonEvent::MessageUnsnoozed {
            message_id: mxr_core::MessageId::new(),
        };
        let unsnooze = payload_for_non_mail_event(&unsnooze_event).unwrap();
        let json = unsnooze.to_apns_json();
        assert_eq!(json["aps"]["sound"], "default");
        assert_eq!(json["deep_link"], "mxr://now");
        assert!(non_mail_event_allowed(
            &unsnooze_event,
            &PushNotificationPreferences::default()
        ));

        let reminder_event = DaemonEvent::ReminderTriggered {
            sent_message_id: mxr_core::MessageId::new(),
        };
        let reminder = payload_for_non_mail_event(&reminder_event).unwrap();
        assert_eq!(reminder.deep_link, "mxr://messages");
        assert!(non_mail_event_allowed(
            &reminder_event,
            &PushNotificationPreferences::default()
        ));
        assert!(!non_mail_event_allowed(
            &reminder_event,
            &PushNotificationPreferences {
                people: false,
                ..PushNotificationPreferences::default()
            }
        ));

        let thread_id = ThreadId::new();
        let breakthrough_event = DaemonEvent::ImportantBreakthrough {
            account_id: mxr_core::AccountId::new(),
            message_id: MessageId::new(),
            thread_id: thread_id.clone(),
            sender_name: Some("Clinic".into()),
            sender_email: "appointments@clinic.example".into(),
            subject: "Appointment moved to 09:00".into(),
            level: "important".into(),
            reason: "Clinic moved tomorrow's appointment earlier.".into(),
        };
        let breakthrough = payload_for_non_mail_event(&breakthrough_event).unwrap();
        assert_eq!(breakthrough.title, "Important: Clinic");
        assert!(breakthrough.body.contains("Appointment moved to 09:00"));
        assert!(breakthrough
            .body
            .contains("Clinic moved tomorrow's appointment earlier."));
        assert_eq!(breakthrough.deep_link, format!("mxr://thread/{thread_id}"));
        assert!(non_mail_event_allowed(
            &breakthrough_event,
            &PushNotificationPreferences::default()
        ));
        assert!(!non_mail_event_allowed(
            &breakthrough_event,
            &PushNotificationPreferences {
                important: false,
                ..PushNotificationPreferences::default()
            }
        ));
    }
}

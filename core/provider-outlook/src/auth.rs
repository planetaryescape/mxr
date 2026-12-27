use crate::error::OutlookError;
use mxr_keychain::saved_tokens::{self, SaveTokensError, SavedTokens};
use mxr_keychain::token_encryption::{SystemTokenKeyStore, TokenKeyStore};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

const KEYCHAIN_SERVICE: &str = "mxr-outlook-oauth";
static TOKEN_FILES: Mutex<()> = Mutex::new(());

/// Bundled Azure app client ID for mxr.
/// Build with `OUTLOOK_CLIENT_ID` env var set, or users provide their own in config.
pub const BUNDLED_CLIENT_ID: Option<&str> = option_env!("OUTLOOK_CLIENT_ID");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlookTenant {
    Personal,
    Work,
}

impl OutlookTenant {
    fn device_code_url(&self) -> &'static str {
        match self {
            Self::Personal => "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode",
            Self::Work => "https://login.microsoftonline.com/organizations/oauth2/v2.0/devicecode",
        }
    }

    fn token_url(&self) -> &'static str {
        match self {
            Self::Personal => "https://login.microsoftonline.com/consumers/oauth2/v2.0/token",
            Self::Work => "https://login.microsoftonline.com/organizations/oauth2/v2.0/token",
        }
    }
}

const SCOPES: &str =
    "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access";

/// Seconds before expiry at which we proactively refresh the token.
const REFRESH_MARGIN_SECS: i64 = 300;

/// Upper bound on any single OAuth HTTP call (device-code start, token
/// poll, refresh). reqwest has no default timeout, so a half-open socket
/// would otherwise hang the caller indefinitely — for `refresh_access_token`
/// that means wedging whichever sync or send currently holds the
/// per-account provider lock. The Gmail provider was bitten by exactly
/// this class of hang; see its `TOKEN_REFRESH_TIMEOUT`/`GMAIL_HTTP_TIMEOUT`.
const OAUTH_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Consecutive transport failures tolerated while polling the token
/// endpoint during the device-code flow. RFC 8628 polling is designed to
/// tolerate transient failures — a single timed-out poll must not abandon
/// a device code the user is still typing in.
const DEVICE_POLL_MAX_TRANSPORT_FAILURES: u32 = 6;

/// Client for OAuth endpoints, with timeouts applied. Cached: reqwest
/// clients hold a connection pool, and `refresh_access_token` runs
/// roughly hourly per account during steady-state sync. The builder only
/// fails on TLS-backend misconfiguration; fall back to the default client
/// (loudly — it has no timeouts) rather than making auth impossible.
fn oauth_http_client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(OAUTH_HTTP_TIMEOUT)
                .connect_timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "failed to configure OAuth HTTP timeouts; using default client without timeouts");
                    reqwest::Client::new()
                })
        })
        .clone()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlookTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
}

impl OutlookTokens {
    pub fn is_near_expiry(&self) -> bool {
        let now = chrono::Utc::now().timestamp();
        self.expires_at - now < REFRESH_MARGIN_SECS
    }
}

#[derive(Debug, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    /// Full URL with user_code pre-filled (open this directly — no manual code entry needed).
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
    error_description: Option<String>,
}

pub struct OutlookAuth {
    client_id: String,
    token_ref: String,
    tenant: OutlookTenant,
    token_url: String,
    token_root: PathBuf,
    keys: Arc<dyn TokenKeyStore>,
    tried_to_encrypt: Arc<AtomicBool>,
}

impl OutlookAuth {
    pub fn new(client_id: String, token_ref: String, tenant: OutlookTenant) -> Self {
        Self {
            client_id,
            token_ref,
            tenant,
            token_url: tenant.token_url().to_string(),
            token_root: legacy_token_root(),
            keys: system_keys(KEYCHAIN_SERVICE),
            tried_to_encrypt: Arc::default(),
        }
    }

    pub fn with_storage(mut self, token_root: PathBuf, keychain_service: String) -> Self {
        self.token_root = token_root;
        self.keys = system_keys(&keychain_service);
        self
    }

    pub fn bundled_client_id() -> Option<&'static str> {
        BUNDLED_CLIENT_ID
    }

    pub fn tenant_kind(&self) -> OutlookTenant {
        self.tenant
    }

    fn token_path(&self) -> PathBuf {
        let safe_ref = self
            .token_ref
            .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0'], "_");
        self.token_root.join(format!("{safe_ref}.json"))
    }

    fn token_file(&self) -> TokenFile {
        TokenFile {
            path: self.token_path(),
            token_ref: self.token_ref.clone(),
            keys: self.keys.clone(),
            tried_to_encrypt: self.tried_to_encrypt.clone(),
        }
    }

    pub async fn load_tokens(&self) -> Result<Option<OutlookTokens>, OutlookError> {
        let file = self.token_file();
        tokio::task::spawn_blocking(move || file.load())
            .await
            .map_err(std::io::Error::other)?
    }

    pub async fn save_tokens(&self, tokens: &OutlookTokens) -> Result<(), OutlookError> {
        let file = self.token_file();
        let content = serde_json::to_string(tokens)?;
        tokio::task::spawn_blocking(move || file.save(&content))
            .await
            .map_err(std::io::Error::other)?
    }

    /// Initiate the device code flow. Returns the response with `user_code` and `verification_uri`
    /// for the user to complete in a browser.
    pub async fn start_device_flow(&self) -> Result<DeviceCodeResponse, OutlookError> {
        let client = oauth_http_client();
        let response = client
            .post(self.tenant.device_code_url())
            .form(&[("client_id", self.client_id.as_str()), ("scope", SCOPES)])
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(OutlookError::OAuth2(format!(
                "device code request failed ({status}): {text}"
            )));
        }

        let device_code_resp: DeviceCodeResponse = response.json().await?;
        Ok(device_code_resp)
    }

    /// Poll the token endpoint until auth completes, user declines, or the code expires.
    /// `interval` is the polling interval in seconds (from `start_device_flow` response).
    pub async fn poll_for_token(
        &self,
        device_code: &str,
        interval: u64,
    ) -> Result<OutlookTokens, OutlookError> {
        let client = oauth_http_client();
        let mut poll_interval = std::time::Duration::from_secs(interval.max(5));
        let mut transport_failures = 0u32;

        loop {
            tokio::time::sleep(poll_interval).await;

            let sent = client
                .post(&self.token_url)
                .form(&[
                    ("client_id", self.client_id.as_str()),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("device_code", device_code),
                ])
                .send()
                .await;
            let resp = match sent {
                Ok(response) => match response.json::<TokenResponse>().await {
                    Ok(resp) => {
                        transport_failures = 0;
                        resp
                    }
                    Err(error) => {
                        transport_failures += 1;
                        if transport_failures >= DEVICE_POLL_MAX_TRANSPORT_FAILURES {
                            return Err(error.into());
                        }
                        continue;
                    }
                },
                Err(error) => {
                    transport_failures += 1;
                    if transport_failures >= DEVICE_POLL_MAX_TRANSPORT_FAILURES {
                        return Err(error.into());
                    }
                    continue;
                }
            };

            match resp.error.as_deref() {
                None => {
                    let access_token = resp.access_token.ok_or_else(|| {
                        OutlookError::OAuth2("no access_token in response".into())
                    })?;
                    let refresh_token = resp.refresh_token.ok_or_else(|| {
                        OutlookError::OAuth2("no refresh_token in response".into())
                    })?;
                    let expires_in = resp.expires_in.unwrap_or(3600);
                    let expires_at = chrono::Utc::now().timestamp() + expires_in as i64;
                    return Ok(OutlookTokens {
                        access_token,
                        refresh_token,
                        expires_at,
                    });
                }
                Some("authorization_pending") => {
                    continue;
                }
                Some("slow_down") => {
                    // RFC 8628 §3.5: increase interval by 5 seconds and keep polling
                    poll_interval += std::time::Duration::from_secs(5);
                    continue;
                }
                Some("authorization_declined") => {
                    return Err(OutlookError::AuthDeclined);
                }
                Some("expired_token" | "bad_verification_code") => {
                    return Err(OutlookError::DeviceCodeExpired);
                }
                Some(other) => {
                    let desc = resp.error_description.unwrap_or_default();
                    return Err(OutlookError::OAuth2(format!("{other}: {desc}")));
                }
            }
        }
    }

    pub async fn refresh_access_token(
        &self,
        tokens: &OutlookTokens,
    ) -> Result<OutlookTokens, OutlookError> {
        let client = oauth_http_client();
        let resp = client
            .post(&self.token_url)
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", tokens.refresh_token.as_str()),
                ("scope", SCOPES),
            ])
            .send()
            .await?
            .json::<TokenResponse>()
            .await?;

        if let Some(err) = resp.error {
            let desc = resp.error_description.unwrap_or_default();
            return Err(OutlookError::OAuth2(format!("{err}: {desc}")));
        }

        let access_token = resp
            .access_token
            .ok_or_else(|| OutlookError::OAuth2("no access_token in refresh response".into()))?;
        let refresh_token = resp
            .refresh_token
            .unwrap_or_else(|| tokens.refresh_token.clone());
        let expires_in = resp.expires_in.unwrap_or(3600);
        let expires_at = chrono::Utc::now().timestamp() + expires_in as i64;

        Ok(OutlookTokens {
            access_token,
            refresh_token,
            expires_at,
        })
    }

    /// Returns a valid access token, refreshing if near expiry.
    /// Saves refreshed tokens back to disk.
    pub async fn get_valid_access_token(&self) -> Result<String, OutlookError> {
        let tokens = self
            .load_tokens()
            .await?
            .ok_or(OutlookError::TokenExpired)?;

        if tokens.is_near_expiry() {
            let refreshed = self.refresh_access_token(&tokens).await?;
            self.save_tokens(&refreshed).await?;
            Ok(refreshed.access_token)
        } else {
            Ok(tokens.access_token)
        }
    }
}

struct TokenFile {
    path: PathBuf,
    token_ref: String,
    keys: Arc<dyn TokenKeyStore>,
    tried_to_encrypt: Arc<AtomicBool>,
}

impl TokenFile {
    fn load(&self) -> Result<Option<OutlookTokens>, OutlookError> {
        let _guard = TOKEN_FILES.lock().unwrap_or_else(PoisonError::into_inner);
        match saved_tokens::read(&self.token_ref, &self.path, self.keys.as_ref()) {
            Ok(SavedTokens::Plain(bytes)) => {
                let tokens = serde_json::from_slice(&bytes)?;
                if !self.tried_to_encrypt.swap(true, Ordering::Relaxed) {
                    saved_tokens::encrypt_plain_file(
                        &self.token_ref,
                        &self.path,
                        &bytes,
                        self.keys.as_ref(),
                    );
                }
                Ok(Some(tokens))
            }
            Ok(SavedTokens::Opened(bytes)) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Ok(SavedTokens::Locked(error)) => Err(OutlookError::SignInLocked(error.to_string())),
            Ok(SavedTokens::KeyLost) => Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self, content: &str) -> Result<(), OutlookError> {
        let _guard = TOKEN_FILES.lock().unwrap_or_else(PoisonError::into_inner);
        saved_tokens::write(&self.path, content, self.keys.as_ref()).map_err(|error| match error {
            SaveTokensError::Locked(_) => OutlookError::SignInLocked(error.to_string()),
            SaveTokensError::Io(error) => error.into(),
        })
    }
}

fn system_keys(keychain_service: &str) -> Arc<dyn TokenKeyStore> {
    Arc::new(SystemTokenKeyStore::new(
        keychain_service,
        "mxr Outlook token key",
    ))
}

fn legacy_token_root() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("mxr")
        .join("tokens")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_keychain::token_encryption::{test_store::FakeKeyStore, TokenKeyError};
    use wiremock::matchers::{body_string_contains, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn locked() -> TokenKeyError {
        TokenKeyError::Unavailable("synthetic lock".into())
    }

    fn auth(directory: &tempfile::TempDir, keys: &Arc<FakeKeyStore>) -> OutlookAuth {
        let mut auth = OutlookAuth::new("client".into(), "work".into(), OutlookTenant::Work);
        auth.token_root = directory.path().to_path_buf();
        auth.keys = keys.clone();
        auth.token_url = "http://127.0.0.1:1/unused".into();
        auth
    }

    fn tokens(access: &str, expires_at: i64) -> OutlookTokens {
        OutlookTokens {
            access_token: access.into(),
            refresh_token: format!("{access}-refresh"),
            expires_at,
        }
    }

    fn later() -> i64 {
        chrono::Utc::now().timestamp() + 3600
    }

    fn on_disk(auth: &OutlookAuth) -> std::io::Result<String> {
        std::fs::read_to_string(auth.token_path())
    }

    #[tokio::test]
    async fn failed_save_leaves_no_temporary_file_behind() -> TestResult {
        let directory = tempfile::tempdir()?;
        let auth = auth(&directory, &FakeKeyStore::failing(TokenKeyError::Disabled));
        std::fs::create_dir(auth.token_path())?;

        assert!(auth.save_tokens(&tokens("access", 0)).await.is_err());

        assert_eq!(std::fs::read_dir(directory.path())?.count(), 1);
        assert!(auth.token_path().is_dir());
        Ok(())
    }

    #[tokio::test]
    async fn a_new_sign_in_is_encrypted_and_opens_again() -> TestResult {
        let directory = tempfile::tempdir()?;
        let keys = FakeKeyStore::failing(TokenKeyError::Missing);
        let first = auth(&directory, &keys);

        first.save_tokens(&tokens("new-access", later())).await?;

        assert!(!on_disk(&first)?.contains("new-access"));
        let reopened = auth(&directory, &keys);
        assert_eq!(reopened.get_valid_access_token().await?, "new-access");
        Ok(())
    }

    #[tokio::test]
    async fn an_old_plain_file_is_encrypted_without_a_new_sign_in() -> TestResult {
        let directory = tempfile::tempdir()?;
        let keys = FakeKeyStore::failing(TokenKeyError::Missing);
        let auth = auth(&directory, &keys);
        let plain = serde_json::to_string_pretty(&tokens("old-access", later()))?;
        std::fs::write(auth.token_path(), plain)?;

        assert_eq!(auth.get_valid_access_token().await?, "old-access");
        assert!(!on_disk(&auth)?.contains("old-access"));
        assert_eq!(auth.get_valid_access_token().await?, "old-access");
        Ok(())
    }

    #[tokio::test]
    async fn a_refreshed_token_is_saved_encrypted() -> TestResult {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_string_contains("refresh_token=stale-refresh"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "fresh-access",
                "refresh_token": "fresh-refresh",
                "expires_in": 3600,
            })))
            .expect(1)
            .mount(&server)
            .await;
        let directory = tempfile::tempdir()?;
        let keys = FakeKeyStore::failing(TokenKeyError::Missing);
        let mut auth = auth(&directory, &keys);
        auth.token_url = server.uri();
        auth.save_tokens(&tokens("stale", 0)).await?;

        assert_eq!(auth.get_valid_access_token().await?, "fresh-access");

        assert!(!on_disk(&auth)?.contains("fresh"));
        let saved = auth.load_tokens().await?.ok_or("no saved sign-in")?;
        assert_eq!(saved.refresh_token, "fresh-refresh");
        assert_eq!(auth.get_valid_access_token().await?, "fresh-access");
        Ok(())
    }

    #[tokio::test]
    async fn without_a_key_store_the_file_stays_plain_and_usable() -> TestResult {
        for error in [TokenKeyError::Disabled, locked()] {
            let directory = tempfile::tempdir()?;
            let auth = auth(&directory, &FakeKeyStore::failing(error));

            auth.save_tokens(&tokens("plain-access", later())).await?;

            assert_eq!(auth.get_valid_access_token().await?, "plain-access");
            assert!(on_disk(&auth)?.contains("plain-access"));
        }
        Ok(())
    }

    #[tokio::test]
    async fn a_broken_key_store_is_asked_once_for_an_old_plain_file() -> TestResult {
        #[derive(Default)]
        struct Broken(std::sync::atomic::AtomicUsize);
        impl TokenKeyStore for Broken {
            fn read(&self) -> Result<[u8; 32], TokenKeyError> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Err(locked())
            }
            fn create(&self, _: &[u8; 32]) -> Result<(), TokenKeyError> {
                Err(locked())
            }
        }
        let directory = tempfile::tempdir()?;
        let broken = Arc::new(Broken::default());
        let mut auth = auth(&directory, &FakeKeyStore::failing(locked()));
        auth.keys = broken.clone();
        std::fs::write(
            auth.token_path(),
            serde_json::to_string(&tokens("plain", later()))?,
        )?;

        for _ in 0..3 {
            assert_eq!(auth.get_valid_access_token().await?, "plain");
        }

        assert_eq!(broken.0.load(Ordering::Relaxed), 1);
        assert!(on_disk(&auth)?.contains("plain"));
        Ok(())
    }

    #[tokio::test]
    async fn a_locked_key_store_keeps_the_sign_in_and_recovers() -> TestResult {
        let directory = tempfile::tempdir()?;
        let keys = FakeKeyStore::failing(TokenKeyError::Missing);
        let auth = auth(&directory, &keys);
        auth.save_tokens(&tokens("kept", later())).await?;
        let before = on_disk(&auth)?;
        let key = keys.read();

        keys.replace(Err(locked()));
        for result in [
            auth.get_valid_access_token().await.map(drop),
            auth.save_tokens(&tokens("other", later())).await,
        ] {
            let error = result.err().ok_or("a locked store must fail")?;
            assert!(matches!(error, OutlookError::SignInLocked(_)));
            assert!(error.to_string().contains("temporarily unavailable"));
            assert!(error.to_string().contains("synthetic lock"));
        }
        assert_eq!(on_disk(&auth)?, before);

        keys.replace(key);
        assert_eq!(auth.get_valid_access_token().await?, "kept");
        Ok(())
    }

    #[tokio::test]
    async fn a_lost_or_wrong_key_asks_for_a_new_sign_in_and_then_works() -> TestResult {
        for state in [Err(TokenKeyError::Missing), Ok([9; 32])] {
            let directory = tempfile::tempdir()?;
            let keys = FakeKeyStore::failing(TokenKeyError::Missing);
            let auth = auth(&directory, &keys);
            auth.save_tokens(&tokens("lost", later())).await?;

            keys.replace(state);
            assert!(auth.load_tokens().await?.is_none());
            assert!(matches!(
                auth.get_valid_access_token().await,
                Err(OutlookError::TokenExpired)
            ));

            auth.save_tokens(&tokens("again", later())).await?;
            assert_eq!(auth.get_valid_access_token().await?, "again");
        }
        Ok(())
    }
}

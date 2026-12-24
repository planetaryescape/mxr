//! `TokenStorage` impl that persists yup-oauth2 token caches in a private,
//! encrypted file on disk. The key is in the OS secret store (see
//! `token_encryption`). Without a secret store, or with `MXR_KEYCHAIN=off`, the file
//! stays plain text and only its `0600` mode protects it.
//!
//! When the file is missing, a cache that an older build kept in the OS
//! keychain is copied to it.
//!
//! The encrypted text is `[ { "scopes": [...], "token": <TokenInfo> }, ... ]`,
//! the JSON shape of yup-oauth2's `DiskStorage`. A plain file in that shape is
//! encrypted when it is loaded.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use yup_oauth2::storage::{TokenInfo, TokenStorage, TokenStorageError};

use crate::token_cache_file;
use crate::token_cipher::{seal, SealedTokens};
use crate::token_encryption::{read_or_create, SystemTokenKeyStore, TokenKeyError, TokenKeyStore};

pub(crate) const KEYCHAIN_SERVICE: &str = "mxr-gmail-oauth";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeychainTokenCacheErrorKind {
    NotFound,
    Access,
    #[cfg(target_os = "macos")]
    InvalidData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct KeychainTokenCacheError {
    kind: KeychainTokenCacheErrorKind,
    message: String,
}

impl KeychainTokenCacheError {
    fn not_found(message: impl Into<String>) -> Self {
        Self {
            kind: KeychainTokenCacheErrorKind::NotFound,
            message: message.into(),
        }
    }

    fn access(message: impl Into<String>) -> Self {
        Self {
            kind: KeychainTokenCacheErrorKind::Access,
            message: message.into(),
        }
    }

    #[cfg(target_os = "macos")]
    fn invalid_data(message: impl Into<String>) -> Self {
        Self {
            kind: KeychainTokenCacheErrorKind::InvalidData,
            message: message.into(),
        }
    }

    fn is_not_found(&self) -> bool {
        self.kind == KeychainTokenCacheErrorKind::NotFound
    }
}

impl std::fmt::Display for KeychainTokenCacheError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct StoredToken {
    scopes: Vec<String>,
    token: TokenInfo,
}

#[derive(Clone)]
pub(crate) struct DiskTokenStorage {
    path: PathBuf,
    token_ref: String,
    cache: Arc<Mutex<Vec<StoredToken>>>,
    locked: Arc<Mutex<Option<String>>>,
    keys: Arc<dyn TokenKeyStore>,
}

#[derive(Default)]
struct LoadedTokens {
    tokens: Vec<StoredToken>,
    locked: Option<String>,
}

impl LoadedTokens {
    fn ready(tokens: Vec<StoredToken>) -> Self {
        Self {
            tokens,
            locked: None,
        }
    }
}

impl DiskTokenStorage {
    pub(crate) fn new_with_service(token_ref: &str, path: PathBuf, keychain_service: &str) -> Self {
        let keys = Arc::new(SystemTokenKeyStore::new(keychain_service));
        Self::open(token_ref, path, keys, || {
            read_keychain_token_cache(keychain_service, token_ref)
        })
    }

    fn open(
        token_ref: &str,
        path: PathBuf,
        keys: Arc<dyn TokenKeyStore>,
        read_keychain: impl FnOnce() -> Result<String, KeychainTokenCacheError>,
    ) -> Self {
        let loaded = load_initial(token_ref, &path, keys.as_ref(), read_keychain);
        Self {
            path,
            token_ref: token_ref.to_string(),
            cache: Arc::new(Mutex::new(loaded.tokens)),
            locked: Arc::new(Mutex::new(loaded.locked)),
            keys,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.cache.lock().map_or(true, |cache| cache.is_empty())
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.locked.lock().is_ok_and(|locked| locked.is_some())
    }

    pub(crate) fn unlock(&self) -> Result<(), String> {
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| "token cache mutex poisoned".to_string())?;
        let mut locked = self
            .locked
            .lock()
            .map_err(|_| "token lock state poisoned".to_string())?;
        if locked.is_none() {
            return Ok(());
        }
        let loaded = read_disk_token_cache(&self.token_ref, &self.path, self.keys.as_ref())
            .unwrap_or_default();
        *locked = loaded.locked;
        if let Some(reason) = locked.as_ref() {
            return Err(reason.clone());
        }
        *cache = loaded.tokens;
        Ok(())
    }

    fn persist(&self, json: &str) -> std::io::Result<()> {
        write_token_cache(&self.path, json, self.keys.as_ref())?;
        if let Ok(mut locked) = self.locked.lock() {
            *locked = None;
        }
        Ok(())
    }
}

fn write_token_cache(
    path: &std::path::Path,
    json: &str,
    keys: &dyn TokenKeyStore,
) -> std::io::Result<()> {
    match read_or_create(keys) {
        Ok(key) => token_cache_file::write(path, &seal(&key, json)?),
        Err(TokenKeyError::Disabled) => token_cache_file::write(path, json),
        Err(error) => {
            let encrypted =
                std::fs::read(path).is_ok_and(|bytes| SealedTokens::parse(&bytes).is_some());
            if encrypted {
                return Err(std::io::Error::other(format!(
                    "{error}. Unlock it and try again"
                )));
            }
            tracing::warn!(%error, "saving the OAuth token cache without encryption");
            token_cache_file::write(path, json)
        }
    }
}

pub(crate) fn keychain_disabled() -> bool {
    std::env::var("MXR_KEYCHAIN").is_ok_and(|value| value.eq_ignore_ascii_case("off"))
}

#[cfg(target_os = "macos")]
fn keychain_password_options(
    service: &str,
    token_ref: &str,
) -> security_framework::passwords::PasswordOptions {
    security_framework::passwords::PasswordOptions::new_generic_password(service, token_ref)
}

#[cfg(target_os = "macos")]
fn map_security_error(
    context: &str,
    error: security_framework::base::Error,
) -> KeychainTokenCacheError {
    if error.code() == security_framework_sys::base::errSecItemNotFound {
        return KeychainTokenCacheError::not_found(format!("{context}: {error}"));
    }
    KeychainTokenCacheError::access(format!("{context}: {error}"))
}

#[cfg(target_os = "macos")]
fn with_disabled_keychain_ui<T>(
    operation: impl FnOnce() -> Result<T, security_framework::base::Error>,
) -> Result<T, KeychainTokenCacheError> {
    let _interaction_lock =
        security_framework::os::macos::keychain::SecKeychain::disable_user_interaction()
            .map_err(|error| map_security_error("Failed to disable keychain UI", error))?;
    operation().map_err(|error| map_security_error("macOS keychain operation failed", error))
}

#[cfg(target_os = "macos")]
fn read_keychain_token_cache(
    keychain_service: &str,
    token_ref: &str,
) -> Result<String, KeychainTokenCacheError> {
    if keychain_disabled() {
        return Err(KeychainTokenCacheError::not_found(
            "keychain disabled via MXR_KEYCHAIN=off",
        ));
    }
    let bytes = with_disabled_keychain_ui(|| {
        security_framework::passwords::generic_password(keychain_password_options(
            keychain_service,
            token_ref,
        ))
    })?;
    String::from_utf8(bytes)
        .map_err(|_| KeychainTokenCacheError::invalid_data("stored OAuth token cache is not UTF-8"))
}

#[cfg(not(target_os = "macos"))]
fn read_keychain_token_cache(
    keychain_service: &str,
    token_ref: &str,
) -> Result<String, KeychainTokenCacheError> {
    if keychain_disabled() {
        return Err(KeychainTokenCacheError::not_found(
            "keychain disabled via MXR_KEYCHAIN=off",
        ));
    }
    let entry = keyring::Entry::new(keychain_service, token_ref)
        .map_err(|error| KeychainTokenCacheError::access(error.to_string()))?;
    entry.get_password().map_err(|error| match error {
        keyring::Error::NoEntry => KeychainTokenCacheError::not_found(error.to_string()),
        _ => KeychainTokenCacheError::access(error.to_string()),
    })
}

fn log_keychain_read_error(token_ref: &str, error: &KeychainTokenCacheError) {
    if error.is_not_found() {
        tracing::debug!(
            token_ref = %token_ref,
            "OAuth token cache not present in keychain"
        );
    } else {
        tracing::warn!(
            token_ref = %token_ref,
            error = %error,
            "keychain read failed; falling back to disk cache if present"
        );
    }
}

fn load_initial(
    token_ref: &str,
    path: &std::path::Path,
    keys: &dyn TokenKeyStore,
    read_keychain: impl FnOnce() -> Result<String, KeychainTokenCacheError>,
) -> LoadedTokens {
    if let Some(loaded) = read_disk_token_cache(token_ref, path, keys) {
        return loaded;
    }
    let payload = match read_keychain() {
        Ok(payload) => payload,
        Err(error) => {
            log_keychain_read_error(token_ref, &error);
            return LoadedTokens::default();
        }
    };
    let Ok(parsed) = serde_json::from_str::<Vec<StoredToken>>(&payload) else {
        tracing::warn!(token_ref = %token_ref, "keychain OAuth token cache is not valid JSON; ignoring it");
        return LoadedTokens::default();
    };
    match write_token_cache(path, &payload, keys) {
        Ok(()) => tracing::info!(
            token_ref = %token_ref,
            "copied OAuth token cache from keychain to disk"
        ),
        Err(error) => tracing::warn!(
            token_ref = %token_ref,
            error = %error,
            "could not copy OAuth token cache from keychain to disk"
        ),
    }
    LoadedTokens::ready(parsed)
}

/// `None` only when the file does not exist. An unreadable or malformed file
/// loads as an empty cache, so the keychain never replaces it. A file whose key
/// is gone also loads as empty, and the account asks for a new sign-in.
fn read_disk_token_cache(
    token_ref: &str,
    path: &std::path::Path,
    keys: &dyn TokenKeyStore,
) -> Option<LoadedTokens> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(token_ref = %token_ref, error = %error, "could not read OAuth token cache file");
            return Some(LoadedTokens::default());
        }
    };
    if let Some(sealed) = SealedTokens::parse(&bytes) {
        return Some(open_sealed(token_ref, &sealed, keys));
    }
    match serde_json::from_slice::<Vec<StoredToken>>(&bytes) {
        Ok(tokens) => {
            encrypt_plain_file(token_ref, path, &bytes, keys);
            Some(LoadedTokens::ready(tokens))
        }
        Err(error) => {
            tracing::warn!(token_ref = %token_ref, error = %error, "OAuth token cache file is not valid JSON");
            Some(LoadedTokens::default())
        }
    }
}

fn open_sealed(token_ref: &str, sealed: &SealedTokens, keys: &dyn TokenKeyStore) -> LoadedTokens {
    let key = match keys.read() {
        Ok(key) => key,
        Err(TokenKeyError::Unavailable(reason)) => {
            let error = TokenKeyError::Unavailable(reason).to_string();
            tracing::warn!(token_ref = %token_ref, %error, "cannot open the saved sign-in yet");
            return LoadedTokens {
                tokens: Vec::new(),
                locked: Some(error),
            };
        }
        Err(error) => {
            tracing::warn!(token_ref = %token_ref, %error, "cannot open the saved sign-in; sign in again");
            return LoadedTokens::default();
        }
    };
    let tokens = sealed
        .open(&key)
        .and_then(|plain| serde_json::from_slice(&plain).ok());
    if tokens.is_none() {
        tracing::warn!(token_ref = %token_ref, "the saved sign-in does not match its key; sign in again");
    }
    LoadedTokens::ready(tokens.unwrap_or_default())
}

fn encrypt_plain_file(
    token_ref: &str,
    path: &std::path::Path,
    bytes: &[u8],
    keys: &dyn TokenKeyStore,
) {
    let result = match read_or_create(keys) {
        Ok(key) => String::from_utf8(bytes.to_vec())
            .map_err(std::io::Error::other)
            .and_then(|json| seal(&key, &json))
            .and_then(|sealed| token_cache_file::write(path, &sealed))
            .map_err(|error| error.to_string()),
        Err(TokenKeyError::Disabled) => return,
        Err(error) => Err(error.to_string()),
    };
    match result {
        Ok(()) => tracing::info!(token_ref = %token_ref, "encrypted the OAuth token cache file"),
        Err(error) => {
            tracing::warn!(token_ref = %token_ref, %error, "the OAuth token cache file stays unencrypted");
        }
    }
}

#[async_trait]
impl TokenStorage for DiskTokenStorage {
    async fn set(&self, scopes: &[&str], token: TokenInfo) -> Result<(), TokenStorageError> {
        update_and_persist(&self.cache, normalize_scopes(scopes), token, |json| {
            self.persist(json)
        })
        .map_err(|error| TokenStorageError::Other(error.into()))
    }

    async fn get(&self, scopes: &[&str]) -> Option<TokenInfo> {
        let target = normalize_scopes(scopes);
        let cache = self.cache.lock().ok()?;
        let covers = |stored: &&StoredToken| {
            target
                .iter()
                .all(|scope| stored.scopes.iter().any(|granted| granted == scope))
        };
        cache
            .iter()
            .find(|stored| normalize_scopes_owned(&stored.scopes) == target)
            .or_else(|| cache.iter().find(covers))
            .map(|stored| stored.token.clone())
    }
}

fn update_and_persist(
    cache: &Mutex<Vec<StoredToken>>,
    scopes: Vec<String>,
    token: TokenInfo,
    persist: impl FnOnce(&str) -> std::io::Result<()>,
) -> Result<(), String> {
    let mut cache = cache
        .lock()
        .map_err(|_| "token cache mutex poisoned".to_string())?;
    cache.retain(|stored| normalize_scopes_owned(&stored.scopes) != scopes);
    cache.push(StoredToken { scopes, token });
    let json = serde_json::to_string(&*cache).map_err(|error| error.to_string())?;
    persist(&json).map_err(|error| error.to_string())
}

/// yup-oauth2's storage layer always passes scopes already sorted+deduped
/// (see `Storage::set` in yup-oauth2/src/storage.rs). But the legacy on-disk
/// `DiskStorage` writes scopes in their *original* order, and our migration
/// from disk preserves that order verbatim. Without this normalisation a
/// migrated cache entry would never match a fresh `get()` call and yup-oauth2
/// would fall through to a full interactive-auth flow.
fn normalize_scopes(scopes: &[&str]) -> Vec<String> {
    let mut owned: Vec<String> = scopes.iter().map(|s| (*s).to_string()).collect();
    owned.sort_unstable();
    owned.dedup();
    owned
}

fn normalize_scopes_owned(scopes: &[String]) -> Vec<String> {
    let mut owned = scopes.to_vec();
    owned.sort_unstable();
    owned.dedup();
    owned
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::panic,
        reason = "tests unwrap fixture setup and panic for direct failures"
    )]

    use super::*;
    use crate::token_encryption::test_store::FakeKeyStore;
    use tempfile::tempdir;

    fn no_store() -> Arc<FakeKeyStore> {
        FakeKeyStore::failing(TokenKeyError::Disabled)
    }

    fn new_store() -> Arc<FakeKeyStore> {
        FakeKeyStore::failing(TokenKeyError::Missing)
    }

    fn locked_store() -> TokenKeyError {
        TokenKeyError::Unavailable("synthetic lock".into())
    }

    fn open_file(path: &std::path::Path, keys: &Arc<FakeKeyStore>) -> DiskTokenStorage {
        DiskTokenStorage::open("synthetic", path.to_path_buf(), keys.clone(), || {
            Err(KeychainTokenCacheError::not_found("none"))
        })
    }

    fn with_tokens(tokens: Vec<StoredToken>) -> DiskTokenStorage {
        DiskTokenStorage {
            path: PathBuf::from("unused.json"),
            token_ref: "synthetic".into(),
            cache: Arc::new(Mutex::new(tokens)),
            locked: Arc::default(),
            keys: no_store(),
        }
    }

    async fn saved_access(storage: &DiskTokenStorage) -> Option<String> {
        storage.get(&["synthetic-scope"]).await?.access_token
    }

    fn fake_token(value: &str) -> TokenInfo {
        TokenInfo {
            access_token: Some(value.to_string()),
            refresh_token: Some(format!("{value}-refresh")),
            expires_at: None,
            id_token: None,
        }
    }

    #[test]
    fn disk_cache_loads_without_reading_the_keychain() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        std::fs::write(&path, token_cache_json("disk-access")).unwrap();

        let loaded = load_initial("synthetic", &path, no_store().as_ref(), || {
            panic!("the keychain must not be read when the disk cache exists")
        });

        assert_eq!(
            loaded.tokens[0].token.access_token.as_deref(),
            Some("disk-access")
        );
    }

    #[test]
    fn keychain_cache_is_copied_to_disk_when_the_disk_cache_is_missing() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");

        let loaded = load_initial("synthetic", &path, no_store().as_ref(), || {
            Ok(token_cache_json("keychain-access"))
        });

        assert_eq!(
            loaded.tokens[0].token.access_token.as_deref(),
            Some("keychain-access")
        );
        let on_disk = read_disk_token_cache("synthetic", &path, no_store().as_ref()).unwrap();
        assert_eq!(
            on_disk.tokens[0].token.access_token.as_deref(),
            Some("keychain-access")
        );
    }

    #[test]
    fn unreadable_keychain_without_disk_cache_loads_an_empty_cache() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");

        let loaded = load_initial("synthetic", &path, no_store().as_ref(), || {
            Err(KeychainTokenCacheError::access("errSecAuthFailed"))
        });

        assert!(loaded.tokens.is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn malformed_disk_cache_is_never_replaced_from_the_keychain() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        std::fs::write(&path, "not json").unwrap();

        let loaded = load_initial("synthetic", &path, no_store().as_ref(), || {
            panic!("the keychain must not be read when a disk cache file exists")
        });

        assert!(loaded.tokens.is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
    }

    #[cfg(unix)]
    #[test]
    fn interrupted_disk_replace_reloads_complete_old_token_json() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        std::fs::write(&path, token_cache_json("old-access")).unwrap();

        let result =
            token_cache_file::write_with_hook(&path, &token_cache_json("new-access"), |stage| {
                match stage {
                    token_cache_file::ReplaceStage::BeforeRename => {
                        Err(std::io::Error::other("injected interruption"))
                    }
                    token_cache_file::ReplaceStage::AfterRename => Ok(()),
                }
            });

        assert!(result.is_err());
        let loaded = read_disk_token_cache("synthetic", &path, no_store().as_ref()).unwrap();
        assert_eq!(
            loaded.tokens[0].token.access_token.as_deref(),
            Some("old-access")
        );
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    fn token_cache_json(access_token: &str) -> String {
        serde_json::to_string(&vec![StoredToken {
            scopes: vec!["synthetic-scope".to_string()],
            token: fake_token(access_token),
        }])
        .unwrap()
    }

    #[tokio::test]
    async fn a_new_sign_in_is_encrypted_and_opens_again() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        let keys = new_store();

        let storage = open_file(&path, &keys);
        storage
            .set(&["synthetic-scope"], fake_token("new-access"))
            .await
            .unwrap();

        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("new-access"));
        assert_eq!(
            saved_access(&open_file(&path, &keys)).await.as_deref(),
            Some("new-access")
        );
    }

    #[tokio::test]
    async fn a_plain_file_is_encrypted_when_it_is_loaded() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        std::fs::write(&path, token_cache_json("old-access")).unwrap();
        let keys = new_store();

        let storage = open_file(&path, &keys);

        assert_eq!(saved_access(&storage).await.as_deref(), Some("old-access"));
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("old-access"));
        assert_eq!(
            saved_access(&open_file(&path, &keys)).await.as_deref(),
            Some("old-access")
        );
    }

    #[test]
    fn a_keychain_cache_is_copied_to_an_encrypted_file() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        let loaded = load_initial("synthetic", &path, new_store().as_ref(), || {
            Ok(token_cache_json("keychain-access"))
        });
        assert_eq!(loaded.tokens.len(), 1);
        assert!(SealedTokens::parse(&std::fs::read(&path).unwrap()).is_some());
    }

    #[tokio::test]
    async fn a_locked_store_keeps_the_sign_in_and_recovers_without_a_restart() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        let keys = new_store();
        open_file(&path, &keys)
            .set(&["synthetic-scope"], fake_token("kept"))
            .await
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        let key = keys.read();

        keys.replace(Err(locked_store()));
        let storage = open_file(&path, &keys);
        assert!(storage.is_locked());
        assert!(storage.unlock().unwrap_err().contains("synthetic lock"));
        assert!(storage
            .set(&["synthetic-scope"], fake_token("other"))
            .await
            .is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);

        keys.replace(key);
        storage.unlock().unwrap();
        assert!(!storage.is_locked());
        assert_eq!(saved_access(&storage).await.as_deref(), Some("kept"));
    }

    #[tokio::test]
    async fn a_lost_key_asks_for_a_new_sign_in_and_then_works() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        open_file(&path, &new_store())
            .set(&["synthetic-scope"], fake_token("lost"))
            .await
            .unwrap();

        let keys = new_store();
        let storage = open_file(&path, &keys);
        assert!(storage.is_empty());
        assert!(!storage.is_locked());

        storage
            .set(&["synthetic-scope"], fake_token("again"))
            .await
            .unwrap();
        assert_eq!(
            saved_access(&open_file(&path, &keys)).await.as_deref(),
            Some("again")
        );
    }

    #[tokio::test]
    async fn without_a_secret_store_the_file_stays_plain_and_usable() {
        for error in [TokenKeyError::Disabled, locked_store()] {
            let temp = tempdir().unwrap();
            let path = temp.path().join("tokens.json");
            let keys = FakeKeyStore::failing(error);
            open_file(&path, &keys)
                .set(&["synthetic-scope"], fake_token("plain-access"))
                .await
                .unwrap();
            assert!(std::fs::read_to_string(&path)
                .unwrap()
                .contains("plain-access"));
            assert_eq!(
                saved_access(&open_file(&path, &keys)).await.as_deref(),
                Some("plain-access")
            );
        }
    }

    /// Regression: yup-oauth2's storage layer always passes scopes
    /// sorted+deduped, but the legacy on-disk DiskStorage wrote them in their
    /// original order (typically the order the SDK declared them, which is
    /// `gmail.readonly`, `gmail.modify`, `gmail.labels` — not lexicographic).
    /// A migrated cache row had unsorted scopes; without normalisation, the
    /// ordered comparison missed and yup-oauth2 fell through to a full
    /// interactive-auth flow on the next access — hanging the daemon.
    #[tokio::test]
    async fn get_matches_when_stored_scopes_are_in_a_different_order() {
        let storage = with_tokens(vec![StoredToken {
            scopes: vec![
                "https://www.googleapis.com/auth/gmail.readonly".to_string(),
                "https://www.googleapis.com/auth/gmail.modify".to_string(),
                "https://www.googleapis.com/auth/gmail.labels".to_string(),
            ],
            token: fake_token("legacy-token"),
        }]);

        // yup-oauth2 always passes scopes sorted+deduped to TokenStorage::get.
        let sorted_scopes = [
            "https://www.googleapis.com/auth/gmail.labels",
            "https://www.googleapis.com/auth/gmail.modify",
            "https://www.googleapis.com/auth/gmail.readonly",
        ];

        let token = storage.get(&sorted_scopes).await;
        assert!(
            token.is_some(),
            "stored unsorted scopes must still match a sorted lookup"
        );
        assert_eq!(token.unwrap().access_token.as_deref(), Some("legacy-token"));
    }

    #[tokio::test]
    async fn a_wider_saved_grant_satisfies_the_single_scope() {
        let storage = |scopes: &[&str]| {
            with_tokens(vec![StoredToken {
                scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
                token: fake_token("wide-token"),
            }])
        };
        let wide = storage(&[
            "https://www.googleapis.com/auth/gmail.readonly",
            "https://www.googleapis.com/auth/gmail.modify",
            "https://www.googleapis.com/auth/gmail.labels",
        ]);
        let found = wide.get(crate::auth::GMAIL_SCOPES).await.unwrap();
        assert_eq!(found.access_token.as_deref(), Some("wide-token"));

        let narrow = storage(&["https://www.googleapis.com/auth/gmail.readonly"]);
        assert!(narrow.get(crate::auth::GMAIL_SCOPES).await.is_none());
    }

    #[test]
    fn set_calls_persist_in_cache_update_order() {
        use std::sync::mpsc;
        use std::thread;

        let cache = std::sync::Arc::new(Mutex::new(Vec::new()));
        let (first_entered_tx, first_entered_rx) = mpsc::channel();
        let (release_first_tx, release_first_rx) = mpsc::channel();
        let (second_entered_tx, second_entered_rx) = mpsc::channel();
        let (persisted_tx, persisted_rx) = mpsc::channel();

        let first_cache = std::sync::Arc::clone(&cache);
        let first = thread::spawn(move || {
            update_and_persist(
                &first_cache,
                vec!["scope".into()],
                fake_token("old"),
                |json| {
                    first_entered_tx.send(()).unwrap();
                    release_first_rx.recv().unwrap();
                    persisted_tx.send(json.to_string()).unwrap();
                    Ok(())
                },
            )
        });
        first_entered_rx.recv().unwrap();

        let second_cache = std::sync::Arc::clone(&cache);
        let (second_persisted_tx, second_persisted_rx) = mpsc::channel();
        let second = thread::spawn(move || {
            second_entered_tx.send(()).unwrap();
            update_and_persist(
                &second_cache,
                vec!["scope".into()],
                fake_token("new"),
                |json| {
                    second_persisted_tx.send(json.to_string()).unwrap();
                    Ok(())
                },
            )
        });
        second_entered_rx.recv().unwrap();

        assert!(matches!(
            cache.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        ));
        release_first_tx.send(()).unwrap();
        let old_snapshot = persisted_rx.recv().unwrap();
        let new_snapshot = second_persisted_rx.recv().unwrap();
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();

        let old: Vec<StoredToken> = serde_json::from_str(&old_snapshot).unwrap();
        let new: Vec<StoredToken> = serde_json::from_str(&new_snapshot).unwrap();
        assert_eq!(old[0].token.access_token.as_deref(), Some("old"));
        assert_eq!(new[0].token.access_token.as_deref(), Some("new"));
    }
}

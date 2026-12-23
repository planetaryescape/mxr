//! `TokenStorage` impl that persists yup-oauth2 token caches in a private
//! file on disk. The OS keychain (Keychain Access on macOS, Secret Service on
//! Linux) is read only when that file is missing, to migrate a cache an older
//! build kept there. `MXR_KEYCHAIN=off` skips that read.
//!
//! Format: `[ { "scopes": [...], "token": <TokenInfo> }, ... ]` — same JSON
//! shape as yup-oauth2's `DiskStorage` so a cache migrated from the keychain
//! or the legacy disk path is a straight read-write.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use yup_oauth2::storage::{TokenInfo, TokenStorage, TokenStorageError};

use crate::token_cache_file;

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
    cache: Arc<Mutex<Vec<StoredToken>>>,
}

impl DiskTokenStorage {
    pub(crate) fn new_with_service(token_ref: &str, path: PathBuf, keychain_service: &str) -> Self {
        let cache = load_initial(token_ref, &path, || {
            read_keychain_token_cache(keychain_service, token_ref)
        });
        Self {
            path,
            cache: Arc::new(Mutex::new(cache)),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.cache.lock().map_or(true, |cache| cache.is_empty())
    }

    fn persist(&self, json: &str) -> std::io::Result<()> {
        token_cache_file::write(&self.path, json)
    }
}

fn keychain_disabled() -> bool {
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
    read_keychain: impl FnOnce() -> Result<String, KeychainTokenCacheError>,
) -> Vec<StoredToken> {
    if let Some(cached) = read_disk_token_cache(token_ref, path) {
        return cached;
    }
    let payload = match read_keychain() {
        Ok(payload) => payload,
        Err(error) => {
            log_keychain_read_error(token_ref, &error);
            return Vec::new();
        }
    };
    let Ok(parsed) = serde_json::from_str::<Vec<StoredToken>>(&payload) else {
        tracing::warn!(token_ref = %token_ref, "keychain OAuth token cache is not valid JSON; ignoring it");
        return Vec::new();
    };
    match token_cache_file::write(path, &payload) {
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
    parsed
}

/// `None` only when the file does not exist. An unreadable or malformed file
/// loads as an empty cache, so the keychain never replaces it.
fn read_disk_token_cache(token_ref: &str, path: &std::path::Path) -> Option<Vec<StoredToken>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(token_ref = %token_ref, error = %error, "could not read OAuth token cache file");
            return Some(Vec::new());
        }
    };
    match serde_json::from_slice::<Vec<StoredToken>>(&bytes) {
        Ok(cached) => Some(cached),
        Err(error) => {
            tracing::warn!(token_ref = %token_ref, error = %error, "OAuth token cache file is not valid JSON");
            Some(Vec::new())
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
        cache
            .iter()
            .find(|stored| normalize_scopes_owned(&stored.scopes) == target)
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
    use tempfile::tempdir;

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

        let loaded = load_initial("synthetic", &path, || {
            panic!("the keychain must not be read when the disk cache exists")
        });

        assert_eq!(loaded[0].token.access_token.as_deref(), Some("disk-access"));
    }

    #[test]
    fn keychain_cache_is_copied_to_disk_when_the_disk_cache_is_missing() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");

        let loaded = load_initial("synthetic", &path, || {
            Ok(token_cache_json("keychain-access"))
        });

        assert_eq!(
            loaded[0].token.access_token.as_deref(),
            Some("keychain-access")
        );
        let on_disk = read_disk_token_cache("synthetic", &path).unwrap();
        assert_eq!(
            on_disk[0].token.access_token.as_deref(),
            Some("keychain-access")
        );
    }

    #[test]
    fn unreadable_keychain_without_disk_cache_loads_an_empty_cache() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");

        let loaded = load_initial("synthetic", &path, || {
            Err(KeychainTokenCacheError::access("errSecAuthFailed"))
        });

        assert!(loaded.is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn malformed_disk_cache_is_never_replaced_from_the_keychain() {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tokens.json");
        std::fs::write(&path, "not json").unwrap();

        let loaded = load_initial("synthetic", &path, || {
            panic!("the keychain must not be read when a disk cache file exists")
        });

        assert!(loaded.is_empty());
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
        let loaded = read_disk_token_cache("synthetic", &path).unwrap();
        assert_eq!(loaded[0].token.access_token.as_deref(), Some("old-access"));
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    fn token_cache_json(access_token: &str) -> String {
        serde_json::to_string(&vec![StoredToken {
            scopes: vec!["synthetic-scope".to_string()],
            token: fake_token(access_token),
        }])
        .unwrap()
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
        let temp = tempdir().unwrap();
        let path = temp.path().join("missing.json");
        let storage = DiskTokenStorage {
            path,
            cache: Arc::new(Mutex::new(vec![StoredToken {
                scopes: vec![
                    "https://www.googleapis.com/auth/gmail.readonly".to_string(),
                    "https://www.googleapis.com/auth/gmail.modify".to_string(),
                    "https://www.googleapis.com/auth/gmail.labels".to_string(),
                ],
                token: fake_token("legacy-token"),
            }])),
        };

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

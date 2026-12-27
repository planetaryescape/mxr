use std::io;
use std::path::Path;

use crate::token_cache_file;
use crate::token_cipher::{seal, SealedTokens};
use crate::token_encryption::{read_or_create, TokenKeyError, TokenKeyStore};

#[derive(Debug, PartialEq, Eq)]
pub enum SavedTokens {
    Plain(Vec<u8>),
    Opened(Vec<u8>),
    Locked(TokenKeyError),
    KeyLost,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveTokensError {
    #[error("{0}. Unlock it and try again")]
    Locked(TokenKeyError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub fn read(token_ref: &str, path: &Path, keys: &dyn TokenKeyStore) -> io::Result<SavedTokens> {
    let bytes = std::fs::read(path)?;
    let Some(sealed) = SealedTokens::parse(&bytes) else {
        return Ok(SavedTokens::Plain(bytes));
    };
    let key = match keys.read() {
        Ok(key) => key,
        Err(error @ TokenKeyError::Unavailable(_)) => {
            tracing::warn!(token_ref = %token_ref, %error, "cannot open the saved sign-in yet");
            return Ok(SavedTokens::Locked(error));
        }
        Err(error) => {
            tracing::warn!(token_ref = %token_ref, %error, "cannot open the saved sign-in; sign in again");
            return Ok(SavedTokens::KeyLost);
        }
    };
    Ok(match sealed.open(&key) {
        Some(plain) => SavedTokens::Opened(plain),
        None => {
            tracing::warn!(token_ref = %token_ref, "the saved sign-in does not match its key; sign in again");
            SavedTokens::KeyLost
        }
    })
}

pub fn write(path: &Path, json: &str, keys: &dyn TokenKeyStore) -> Result<(), SaveTokensError> {
    match read_or_create(keys) {
        Ok(key) => token_cache_file::write(path, &seal(&key, json)?)?,
        Err(TokenKeyError::Disabled) => token_cache_file::write(path, json)?,
        Err(error) => {
            let encrypted =
                std::fs::read(path).is_ok_and(|bytes| SealedTokens::parse(&bytes).is_some());
            if encrypted {
                return Err(SaveTokensError::Locked(error));
            }
            tracing::warn!(%error, "saving the OAuth token cache without encryption");
            token_cache_file::write(path, json)?;
        }
    }
    Ok(())
}

pub fn encrypt_plain_file(token_ref: &str, path: &Path, bytes: &[u8], keys: &dyn TokenKeyStore) {
    let result = match read_or_create(keys) {
        Ok(key) => String::from_utf8(bytes.to_vec())
            .map_err(io::Error::other)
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

#[cfg(all(test, unix))]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;
    use crate::token_cache_file::{write_with_hook, ReplaceStage};
    use crate::token_encryption::test_store::FakeKeyStore;

    #[test]
    fn a_stop_while_a_plain_file_is_encrypted_never_loses_the_sign_in() {
        for stop_after_rename in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("tokens.json");
            std::fs::write(&path, "plain-sign-in").unwrap();
            let keys = FakeKeyStore::failing(TokenKeyError::Missing);
            let sealed = seal(&read_or_create(keys.as_ref()).unwrap(), "plain-sign-in").unwrap();

            let stopped = write_with_hook(&path, &sealed, |stage| match stage {
                ReplaceStage::BeforeRename if !stop_after_rename => {
                    Err(io::Error::other("injected stop"))
                }
                ReplaceStage::AfterRename if stop_after_rename => {
                    Err(io::Error::other("injected stop"))
                }
                _ => Ok(()),
            });

            assert!(stopped.is_err());
            let kept = read("synthetic", &path, keys.as_ref()).unwrap();
            let expected = if stop_after_rename {
                SavedTokens::Opened(b"plain-sign-in".to_vec())
            } else {
                SavedTokens::Plain(b"plain-sign-in".to_vec())
            };
            assert_eq!(kept, expected);
            assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
        }
    }
}

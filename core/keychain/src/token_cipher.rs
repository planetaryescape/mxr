use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use serde::{Deserialize, Serialize};

use crate::token_encryption::TokenKey;

const FORMAT: &str = "mxr-encrypted-tokens-v1";

#[derive(Serialize, Deserialize)]
pub struct SealedTokens {
    format: String,
    nonce: String,
    ciphertext: String,
}

impl SealedTokens {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<Self>(bytes)
            .ok()
            .filter(|sealed| sealed.format == FORMAT)
    }

    pub fn open(&self, key: &TokenKey) -> Option<Vec<u8>> {
        let base64 = base64::engine::general_purpose::STANDARD;
        let nonce = base64.decode(&self.nonce).ok()?;
        let mut data = base64.decode(&self.ciphertext).ok()?;
        let nonce = Nonce::try_assume_unique_for_key(&nonce).ok()?;
        let plain = cipher(key)?
            .open_in_place(nonce, Aad::from(FORMAT), &mut data)
            .ok()?;
        Some(plain.to_vec())
    }
}

pub fn seal(key: &TokenKey, plain: &str) -> std::io::Result<String> {
    let failed = || std::io::Error::other("could not encrypt the OAuth tokens");
    let mut nonce = [0; NONCE_LEN];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce)
        .map_err(|_| failed())?;
    let mut data = plain.as_bytes().to_vec();
    cipher(key)
        .ok_or_else(failed)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(FORMAT),
            &mut data,
        )
        .map_err(|_| failed())?;
    let base64 = base64::engine::general_purpose::STANDARD;
    serde_json::to_string(&SealedTokens {
        format: FORMAT.into(),
        nonce: base64.encode(nonce),
        ciphertext: base64.encode(data),
    })
    .map_err(std::io::Error::other)
}

fn cipher(key: &TokenKey) -> Option<LessSafeKey> {
    UnboundKey::new(&AES_256_GCM, key)
        .ok()
        .map(LessSafeKey::new)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "tests unwrap fixture setup for direct failures"
    )]

    use super::*;

    #[test]
    fn sealed_text_hides_the_input_and_opens_only_with_its_key() {
        let sealed = seal(&[1; 32], "secret-refresh").unwrap();
        assert!(!sealed.contains("secret-refresh"));
        assert_ne!(sealed, seal(&[1; 32], "secret-refresh").unwrap());

        let parsed = SealedTokens::parse(sealed.as_bytes()).unwrap();
        assert_eq!(parsed.open(&[1; 32]).unwrap(), b"secret-refresh");
        assert!(parsed.open(&[2; 32]).is_none());
        assert!(SealedTokens::parse(b"[]").is_none());
    }

    #[test]
    fn changed_ciphertext_does_not_open() {
        let sealed = seal(&[1; 32], "secret-refresh").unwrap();
        let mut parsed = SealedTokens::parse(sealed.as_bytes()).unwrap();
        let first = if parsed.ciphertext.starts_with('A') {
            "B"
        } else {
            "A"
        };
        parsed.ciphertext.replace_range(..1, first);
        assert!(parsed.open(&[1; 32]).is_none());
    }
}

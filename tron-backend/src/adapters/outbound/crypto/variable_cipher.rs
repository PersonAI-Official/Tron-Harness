use std::{
    path::Path,
    sync::{Arc, RwLock},
};

use aes_gcm::{
    Aes256Gcm, Nonce, Tag,
    aead::{AeadInPlace, KeyInit},
};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{
    application::variable::VariableCipher,
    domain::variable::{EncryptedVariableValue, VARIABLE_CRYPTO_ALGORITHM, VariableError},
};

const VARIABLE_CRYPTO_KEY_VERSION: &str = "v1";
const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
const MASTER_KEY_ENV: &str = "TRON_MASTER_KEY";
const KEYRING_SERVICE: &str = "ai.personai.tron";

#[derive(Clone)]
pub struct Aes256GcmVariableCipher {
    key: Zeroizing<[u8; KEY_BYTES]>,
}

impl Aes256GcmVariableCipher {
    pub fn from_key_bytes(key: [u8; KEY_BYTES]) -> Self {
        Self {
            key: Zeroizing::new(key),
        }
    }

    pub fn from_key_base64(key_base64: &str) -> Result<Self, VariableError> {
        let trimmed = key_base64.trim();
        if trimmed.is_empty() {
            return Err(VariableError::EncryptionNotConfigured);
        }
        let decoded = Zeroizing::new(
            BASE64
                .decode(trimmed.as_bytes())
                .map_err(|_| VariableError::EncryptionNotConfigured)?,
        );
        if decoded.len() != KEY_BYTES {
            return Err(VariableError::EncryptionNotConfigured);
        }
        let mut key = Zeroizing::new([0u8; KEY_BYTES]);
        key.copy_from_slice(&decoded);
        Ok(Self { key })
    }
}

enum VariableCipherState {
    Configured(Aes256GcmVariableCipher),
    Unavailable,
}

#[derive(Clone)]
pub struct VariableCipherProvider {
    state: Arc<RwLock<VariableCipherState>>,
}

impl VariableCipherProvider {
    /// Load the 256-bit vault master key without ever writing plaintext key
    /// material to disk:
    /// 1. `TRON_MASTER_KEY` environment variable (32-byte Base64, for headless
    ///    servers, Docker, CI, or external KMS injection).
    /// 2. OS credential store (`keyring`) scoped to the profile's database path
    ///    (auto-generated and stored on first launch).
    ///
    /// Fails closed (`Unavailable`) if `TRON_MASTER_KEY` is invalid or if the
    /// OS credential store is unavailable.
    pub fn from_master_key_store(database_url: &str) -> Self {
        let state = match load_master_key(database_url) {
            Ok(cipher) => VariableCipherState::Configured(cipher),
            Err(()) => VariableCipherState::Unavailable,
        };
        Self {
            state: Arc::new(RwLock::new(state)),
        }
    }
}

fn load_master_key(database_url: &str) -> Result<Aes256GcmVariableCipher, ()> {
    if let Ok(raw) = std::env::var(MASTER_KEY_ENV) {
        let env_value = Zeroizing::new(raw);
        if !env_value.trim().is_empty() {
            return Aes256GcmVariableCipher::from_key_base64(env_value.as_str()).map_err(|_| {
                tracing::error!(
                    "{MASTER_KEY_ENV} is invalid; expected a base64-encoded 32-byte AES-256 key"
                );
            });
        }
    }
    load_or_create_keyring_master_key(database_url)
}

fn keyring_account_id(database_url: &str) -> String {
    let raw = database_url.trim();
    let normalized = Path::new(raw)
        .canonicalize()
        .unwrap_or_else(|_| Path::new(raw).to_path_buf())
        .to_string_lossy()
        .replace('\\', "/");
    let digest = Sha256::digest(normalized.as_bytes());
    let mut prefix = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut prefix, "{byte:02x}");
    }
    format!("vault-master-key:{prefix}")
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn load_or_create_keyring_master_key(database_url: &str) -> Result<Aes256GcmVariableCipher, ()> {
    let account_id = keyring_account_id(database_url);
    let entry = match keyring::Entry::new(KEYRING_SERVICE, &account_id) {
        Ok(entry) => entry,
        Err(error) => {
            tracing::warn!(
                %error,
                "failed to open OS keychain entry; set {MASTER_KEY_ENV} (32-byte base64) for headless environments"
            );
            return Err(());
        }
    };
    match entry.get_password() {
        Ok(existing) => {
            let existing = Zeroizing::new(existing);
            Aes256GcmVariableCipher::from_key_base64(existing.as_str()).map_err(|_| {
                tracing::error!(
                    service = KEYRING_SERVICE,
                    account = %account_id,
                    "stored OS keychain master key is invalid; expected a base64-encoded 32-byte AES-256 key"
                );
            })
        }
        Err(keyring::Error::NoEntry) => {
            let mut key = Zeroizing::new([0u8; KEY_BYTES]);
            rand::rng().fill_bytes(&mut *key);
            let encoded = Zeroizing::new(BASE64.encode(&*key));
            if let Err(error) = entry.set_password(encoded.as_str()) {
                tracing::warn!(
                    %error,
                    service = KEYRING_SERVICE,
                    account = %account_id,
                    "failed to save new master key in OS keychain; set {MASTER_KEY_ENV} (32-byte base64) for headless environments"
                );
                return Err(());
            }
            Ok(Aes256GcmVariableCipher { key })
        }
        Err(error) => {
            tracing::warn!(
                %error,
                service = KEYRING_SERVICE,
                account = %account_id,
                "failed to read master key from OS keychain; set {MASTER_KEY_ENV} (32-byte base64) for headless environments"
            );
            Err(())
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn load_or_create_keyring_master_key(_database_url: &str) -> Result<Aes256GcmVariableCipher, ()> {
    tracing::warn!("OS keychain is unsupported on this platform; set {MASTER_KEY_ENV} (32-byte base64)");
    Err(())
}

impl VariableCipher for VariableCipherProvider {
    fn encrypt(
        &self,
        plaintext: &str,
        aad: &[u8],
    ) -> Result<EncryptedVariableValue, VariableError> {
        match &*self
            .state
            .read()
            .unwrap_or_else(|error| error.into_inner())
        {
            VariableCipherState::Configured(cipher) => cipher.encrypt(plaintext, aad),
            VariableCipherState::Unavailable => Err(VariableError::EncryptionNotConfigured),
        }
    }

    fn decrypt(
        &self,
        encrypted: &EncryptedVariableValue,
        aad: &[u8],
    ) -> Result<String, VariableError> {
        match &*self
            .state
            .read()
            .unwrap_or_else(|error| error.into_inner())
        {
            VariableCipherState::Configured(cipher) => cipher.decrypt(encrypted, aad),
            VariableCipherState::Unavailable => Err(VariableError::EncryptionNotConfigured),
        }
    }
}

impl VariableCipher for Aes256GcmVariableCipher {
    fn encrypt(
        &self,
        plaintext: &str,
        aad: &[u8],
    ) -> Result<EncryptedVariableValue, VariableError> {
        let cipher = Aes256Gcm::new_from_slice(&*self.key).map_err(|_| VariableError::EncryptFailed)?;
        let mut nonce = [0u8; NONCE_BYTES];
        rand::rng().fill_bytes(&mut nonce);
        let mut buffer = Zeroizing::new(plaintext.as_bytes().to_vec());
        let tag = cipher
            .encrypt_in_place_detached(Nonce::from_slice(&nonce), aad, buffer.as_mut_slice())
            .map_err(|_| VariableError::EncryptFailed)?;

        Ok(EncryptedVariableValue {
            ciphertext: BASE64.encode(&*buffer),
            nonce: BASE64.encode(nonce),
            tag: BASE64.encode(tag),
            algorithm: VARIABLE_CRYPTO_ALGORITHM.into(),
            key_version: VARIABLE_CRYPTO_KEY_VERSION.into(),
        })
    }

    fn decrypt(
        &self,
        encrypted: &EncryptedVariableValue,
        aad: &[u8],
    ) -> Result<String, VariableError> {
        if encrypted.algorithm != VARIABLE_CRYPTO_ALGORITHM {
            return Err(VariableError::DecryptFailed);
        }
        let nonce = BASE64
            .decode(encrypted.nonce.as_bytes())
            .map_err(|_| VariableError::DecryptFailed)?;
        if nonce.len() != NONCE_BYTES {
            return Err(VariableError::DecryptFailed);
        }
        let mut buffer = Zeroizing::new(
            BASE64
                .decode(encrypted.ciphertext.as_bytes())
                .map_err(|_| VariableError::DecryptFailed)?,
        );
        let tag_bytes = BASE64
            .decode(encrypted.tag.as_bytes())
            .map_err(|_| VariableError::DecryptFailed)?;
        if tag_bytes.len() != TAG_BYTES {
            return Err(VariableError::DecryptFailed);
        }
        let cipher = Aes256Gcm::new_from_slice(&*self.key).map_err(|_| VariableError::DecryptFailed)?;
        cipher
            .decrypt_in_place_detached(
                Nonce::from_slice(&nonce),
                aad,
                buffer.as_mut_slice(),
                Tag::from_slice(&tag_bytes),
            )
            .map_err(|_| VariableError::DecryptFailed)?;
        let plaintext = std::str::from_utf8(&buffer)
            .map(str::to_owned)
            .map_err(|_| VariableError::DecryptFailed)?;
        Ok(plaintext)
    }
}

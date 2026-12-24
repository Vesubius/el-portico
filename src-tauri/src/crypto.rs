use crate::error::{AppError, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::digest::{digest, SHA256};
use ring::hkdf::{KeyType, Salt, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

pub const RECOVERY_KEY_PREFIX: &str = "epk1_";
pub const ENVELOPE_VERSION: u8 = 1;
pub const ENVELOPE_ALG: &str = "AES-256-GCM";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub v: u8,
    pub alg: String,
    pub nonce: String,
    pub ciphertext: String,
}

/// 256-bit key material derived from the user-owned recovery key and account UID.
/// It is only kept in memory while the vault is unlocked, and zeroed on drop.
pub struct VaultKey {
    bytes: [u8; 32],
}

impl Drop for VaultKey {
    fn drop(&mut self) {
        for byte in self.bytes.iter_mut() {
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

impl std::fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultKey(redacted)")
    }
}

struct KeyLen(usize);

impl KeyType for KeyLen {
    fn len(&self) -> usize {
        self.0
    }
}

pub fn generate_recovery_key() -> Result<String> {
    let mut raw = [0u8; 32];
    SystemRandom::new()
        .fill(&mut raw)
        .map_err(|_| AppError::new("rng_failed", "No se pudo generar la clave de recuperación."))?;
    Ok(format!(
        "{}{}",
        RECOVERY_KEY_PREFIX,
        URL_SAFE_NO_PAD.encode(raw)
    ))
}

pub fn parse_recovery_key(input: &str) -> Result<[u8; 32]> {
    let trimmed = input.trim();
    let body = trimmed
        .strip_prefix(RECOVERY_KEY_PREFIX)
        .ok_or_else(invalid_recovery_key)?;
    let decoded = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| invalid_recovery_key())?;
    let bytes: [u8; 32] = decoded
        .try_into()
        .map_err(|_| invalid_recovery_key())?;
    Ok(bytes)
}

fn invalid_recovery_key() -> AppError {
    AppError::new(
        "invalid_recovery_key",
        "La clave de recuperación no es válida.",
    )
}

pub fn derive_vault_key(recovery_key: &[u8; 32], uid: &str) -> Result<VaultKey> {
    let mut salt_input = Vec::with_capacity(48 + uid.len());
    salt_input.extend_from_slice(b"el-portico:kdf-salt:v1:");
    salt_input.extend_from_slice(uid.as_bytes());
    let salt_value = digest(&SHA256, &salt_input);

    let salt = Salt::new(HKDF_SHA256, salt_value.as_ref());
    let prk = salt.extract(recovery_key);
    let okm = prk
        .expand(&[b"el-portico:vault-key:v1"], KeyLen(32))
        .map_err(|_| AppError::new("crypto_error", "No se pudo derivar la clave de la bóveda."))?;
    let mut bytes = [0u8; 32];
    okm.fill(&mut bytes)
        .map_err(|_| AppError::new("crypto_error", "No se pudo derivar la clave de la bóveda."))?;
    Ok(VaultKey { bytes })
}

pub fn random_hex(n_bytes: usize) -> Result<String> {
    let mut raw = vec![0u8; n_bytes];
    SystemRandom::new()
        .fill(&mut raw)
        .map_err(|_| AppError::new("rng_failed", "No se pudo generar aleatoriedad segura."))?;
    let mut out = String::with_capacity(n_bytes * 2);
    for byte in raw {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

pub fn meta_aad(uid: &str) -> String {
    format!("el-portico:v1:{uid}:meta")
}

pub fn draft_aad(uid: &str, book_id: &str) -> String {
    format!("el-portico:v1:{uid}:draft:{book_id}")
}

pub fn entry_aad(uid: &str, book_id: &str, entry_id: &str) -> String {
    format!("el-portico:v1:{uid}:entry:{book_id}:{entry_id}")
}

impl VaultKey {
    pub fn encrypt(&self, aad: &str, plaintext: &[u8]) -> Result<Envelope> {
        let unbound = UnboundKey::new(&AES_256_GCM, &self.bytes)
            .map_err(|_| AppError::new("crypto_error", "No se pudo inicializar el cifrado."))?;
        let key = LessSafeKey::new(unbound);
        let mut nonce_bytes = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce_bytes)
            .map_err(|_| AppError::new("rng_failed", "No se pudo generar el nonce."))?;
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let mut in_out = plaintext.to_vec();
        key.seal_in_place_append_tag(nonce, Aad::from(aad.as_bytes()), &mut in_out)
            .map_err(|_| AppError::new("crypto_error", "No se pudo cifrar el registro."))?;
        Ok(Envelope {
            v: ENVELOPE_VERSION,
            alg: ENVELOPE_ALG.to_string(),
            nonce: URL_SAFE_NO_PAD.encode(nonce_bytes),
            ciphertext: URL_SAFE_NO_PAD.encode(in_out),
        })
    }

    pub fn decrypt(&self, aad: &str, envelope: &Envelope) -> Result<Vec<u8>> {
        if envelope.v != ENVELOPE_VERSION || envelope.alg != ENVELOPE_ALG {
            return Err(AppError::new(
                "unsupported_envelope",
                "El formato del registro cifrado no es compatible.",
            ));
        }
        let nonce_vec = URL_SAFE_NO_PAD
            .decode(&envelope.nonce)
            .map_err(|_| decrypt_failed())?;
        let nonce_bytes: [u8; 12] = nonce_vec.try_into().map_err(|_| decrypt_failed())?;
        let mut in_out = URL_SAFE_NO_PAD
            .decode(&envelope.ciphertext)
            .map_err(|_| decrypt_failed())?;
        let unbound = UnboundKey::new(&AES_256_GCM, &self.bytes)
            .map_err(|_| AppError::new("crypto_error", "No se pudo inicializar el descifrado."))?;
        let key = LessSafeKey::new(unbound);
        let plaintext = key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce_bytes),
                Aad::from(aad.as_bytes()),
                &mut in_out,
            )
            .map_err(|_| decrypt_failed())?;
        Ok(plaintext.to_vec())
    }
}

pub fn decrypt_failed() -> AppError {
    AppError::new(
        "decrypt_failed",
        "No se pudo descifrar el registro con esta clave.",
    )
}


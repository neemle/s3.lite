use rand::TryRng as _;
use crate::internal::kms::conn::{BUILTIN, Conn, DEK};
use crate::internal::kms::errors::{ERR_DECRYPT, ERR_KEY_EXISTS, ERR_KEY_NOT_FOUND, ERR_NOT_SUPPORTED};
use crate::internal::kms::kms::{
    CreateKeyRequest, DEFAULT_LATENCY_BUCKETS, DecryptRequest, GenerateKeyRequest, KMS,
    ListRequest, MACRequest,
};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use hmac::Mac;
use crate::internal::crypto::hmac_sha256;
use crate::internal::admin_types;
use crate::internal::kms::secret_key::secret_key_type::SecretKeyType;
use crate::internal::kms::secret_key::secret_key::SecretKey;
use crate::internal::kms::secret_key::sealed_parts::SealedParts;
use crate::internal::kms::secret_key::ciphertext::Ciphertext;

// sioutil.Random(N)
pub(super) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buffer = [0u8; N];
    rand::rngs::SysRng.try_fill_bytes(&mut buffer).expect("operating system randomness");
    buffer
}

// ParseSecretKey parses s as <key-id>:<base64> and returns a
// KMS that uses s as builtin single key as KMS implementation.
pub fn parse_secret_key(text: &str) -> Result<Box<KMS>> {
    let parts: Vec<&str> = text.splitn(2, ':').collect();
    if parts.len() != 2 {
        return Err(anyhow!("kms: invalid secret key format"));
    }

    let (key_id, b64_key) = (parts[0], parts[1]);
    let key = base64::engine::general_purpose::STANDARD.decode(b64_key)?;
    new_builtin(key_id, &key)
}

// NewBuiltin returns a single-key KMS that derives new DEKs from the
// given key.
pub fn new_builtin(key_id: &str, key: &[u8]) -> Result<Box<KMS>> {
    if key.len() != 32 {
        return Err(anyhow!("kms: invalid key length {}", key.len()));
    }
    Ok(Box::new(KMS {
        type_: BUILTIN,
        default_key: key_id.to_string(),
        conn: Box::new(SecretKey {
            key_id: key_id.to_string(),
            key: key.to_vec(),
        }),
        req_ok: AtomicU64::new(0),
        req_err: AtomicU64::new(0),
        req_fail: AtomicU64::new(0),
        latency_buckets: DEFAULT_LATENCY_BUCKETS.clone(),
        latency: (0..DEFAULT_LATENCY_BUCKETS.len()).map(|_| AtomicU64::new(0)).collect(),
    }))
}

// Splits the IV (16 bytes) and the nonce (12 bytes) off the trailer of a data key ciphertext.
pub(super) fn split_trailer(random: &[u8]) -> ([u8; 16], [u8; 12]) {
    (std::array::from_fn(|index| random[index]), std::array::from_fn(|index| random[16 + index]))
}

// decryptAes256Gcm opens the data key sealed with AES-256-GCM under an HMAC-SHA-256 derived key.
pub(super) fn decrypt_aes256_gcm(key: &[u8], parts: &SealedParts) -> Result<Vec<u8>> {
    let mut mac = hmac_sha256(key);
    mac.update(&parts.iv);
    let aead = Aes256Gcm::new(&mac.finalize().into_bytes());
    aead.decrypt(&Nonce::from(parts.nonce), Payload { msg: parts.ciphertext, aad: parts.aad }).map_err(|_| ERR_DECRYPT.into())
}

// decryptChaCha20Poly1305 opens the data key sealed with ChaCha20-Poly1305 under an HChaCha20 derived key.
pub(super) fn decrypt_cha_cha20_poly1305(key: &[u8], parts: &SealedParts) -> Result<Vec<u8>> {
    use chacha20poly1305::aead::array::Array;
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit as _};
    // chacha20.HChaCha20(s.key, iv)
    let sealing_key = chacha20::hchacha::<chacha20::R20>(&Array::from_fn(|index| key[index]), &Array::from(parts.iv));
    let aead = ChaCha20Poly1305::new(&Array::from_fn(|index| sealing_key[index]));
    aead.decrypt(&chacha20poly1305::Nonce::from(parts.nonce), Payload { msg: parts.ciphertext, aad: parts.aad }).map_err(|_| ERR_DECRYPT.into())
}

// parseCiphertext parses and converts a ciphertext into
// the format expected by a secretKey.
//
// Previous implementations of the secretKey produced a structured
// ciphertext. parseCiphertext converts all previously generated
// formats into the expected format.
pub(crate) fn parse_ciphertext(bytes: &[u8]) -> (Vec<u8>, SecretKeyType) {
    if bytes.len() == 0 {
        return (bytes.to_vec(), SecretKeyType::Aes256);
    }

    if bytes[0] == b'{' && bytes[bytes.len() - 1] == b'}' {
        // JSON object
        let mut ciphertext = Ciphertext::default();
        if let Err(_err) = ciphertext.unmarshal_json(bytes) {
            // It may happen that a random ciphertext starts with '{' and ends with '}'.
            // In such a case, parsing will fail but we must not return an error. Instead
            // we return the ciphertext as it is.
            return (bytes.to_vec(), SecretKeyType::Aes256);
        }

        let mut output: Vec<u8> = Vec::new();
        output.extend_from_slice(&ciphertext.bytes);
        output.extend_from_slice(&ciphertext.iv);
        output.extend_from_slice(&ciphertext.nonce);
        return (output, ciphertext.algorithm);
    }
    (bytes.to_vec(), SecretKeyType::Aes256)
}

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
use crate::internal::kms::secret_key::constants::{AES256GCM, CHACHA20POLY1305, IV_SIZE, NONCE_SIZE};
use crate::internal::kms::secret_key::ciphertext_json::CiphertextJSON;

// ciphertext is a structure that contains the encrypted
// bytes and all relevant information to decrypt these
// bytes again with a cryptographic key.
#[derive(Clone, Default)]
pub(crate) struct Ciphertext {
    pub(crate) algorithm: SecretKeyType,
    pub id: String,
    pub iv: Vec<u8>,
    pub nonce: Vec<u8>,
    pub bytes: Vec<u8>,
}

impl Ciphertext {
// UnmarshalJSON parses the given text as JSON-encoded
    // ciphertext.
    //
    // UnmarshalJSON provides backward-compatible unmarsahaling
    // of existing ciphertext. In the past, ciphertexts were
    // JSON-encoded. Now, ciphertexts are binary-encoded.
    // Therefore, there is no MarshalJSON implementation.
    pub fn unmarshal_json(&mut self, text: &[u8]) -> Result<()> {
        let value: CiphertextJSON = match serde_json::from_slice(text) {
            Ok(value) => value,
            Err(_) => return Err(ERR_DECRYPT.into()),
        };

        let known = value.algorithm == AES256GCM || value.algorithm == CHACHA20POLY1305;
        if !known || value.iv.len() != IV_SIZE || value.nonce.len() != NONCE_SIZE {
            return Err(ERR_DECRYPT.into());
        }

        self.algorithm = if value.algorithm == AES256GCM { SecretKeyType::Aes256 } else { SecretKeyType::ChaCha20 };
        self.id = value.id;
        self.iv = value.iv;
        self.nonce = value.nonce;
        self.bytes = value.bytes;
        Ok(())
    }
}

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

// The IV and nonce a data key ciphertext ends with: 16 + 12 random bytes.
pub(super) const RAND_SIZE: usize = 28;

pub(super) const IV_SIZE: usize = 16;

pub(super) const NONCE_SIZE: usize = 12;

pub(super) const AES256GCM: &str = "AES-256-GCM-HMAC-SHA-256";

pub(super) const CHACHA20POLY1305: &str = "ChaCha20Poly1305";

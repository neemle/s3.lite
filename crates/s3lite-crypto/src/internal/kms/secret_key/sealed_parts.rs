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

// SealedParts are the pieces of a stored data key needed to open it.
pub(super) struct SealedParts<'a> {
    pub(super) iv: [u8; 16],
    pub(super) nonce: [u8; 12],
    pub(super) ciphertext: &'a [u8],
    pub(super) aad: &'a [u8],
}

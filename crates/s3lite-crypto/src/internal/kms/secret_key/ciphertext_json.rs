use super::b64vec;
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

#[derive(Deserialize, Default)]
#[serde(rename = "ciphertextJSON")]
pub(super) struct CiphertextJSON {
    #[serde(rename = "aead", default)]
    pub(super) algorithm: String,
    #[serde(rename = "id", default)]
    pub(super) id: String,
    #[serde(rename = "iv", default, deserialize_with = "b64vec::deserialize")]
    pub(super) iv: Vec<u8>,
    #[serde(rename = "nonce", default, deserialize_with = "b64vec::deserialize")]
    pub(super) nonce: Vec<u8>,
    #[serde(rename = "bytes", default, deserialize_with = "b64vec::deserialize")]
    pub(super) bytes: Vec<u8>,
}

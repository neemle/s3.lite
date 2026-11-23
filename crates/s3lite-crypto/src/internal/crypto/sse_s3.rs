//! PORT OF go-src/internal/crypto/sse-s3.go (221 lines)
#![warn(unused_must_use)]
use crate::internal::crypto::{key, metadata};
use crate::internal::crypto::error::{SseError, errorf};
use crate::internal::crypto::header::header_get;
use crate::internal::crypto::key::{ObjectKey, ObjectPath, SealedKey, path_join};
use crate::internal::crypto::metadata::{META_SEALED_KEY_S3, is_encrypted};
use crate::internal::crypto::sse::{Type, is_requested, parse_sealed_metadata, seal_metadata, unseal_stored_object_key};
use crate::internal::crypto::sse_kms::KmsDataKey;
use base64::Engine as _;
use crate::internal::crypto::sse::Type as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::internal::http as xhttp;
use crate::internal::kms;
use tokio_util::sync::CancellationToken;

pub struct Sses3 {}

// The sealed keys to unseal in one call: the object metadata and the bucket and name of every object, three slices
// of one length.
#[derive(Clone, Copy)]
pub struct SealedBatch<'a> {
    pub metadata: &'a [HashMap<String, String>],
    pub buckets: &'a [String],
    pub objects: &'a [String],
}

// S3 represents AWS SSE-S3. It provides functionality to handle
// SSE-S3 requests.
pub static S3: Sses3 = Sses3 {};

impl Type for Sses3 {
    // String returns the SSE domain as string. For SSE-S3 the
    // domain is "SSE-S3".
    fn string(&self) -> String {
        "SSE-S3".to_string()
    }

    fn is_requested(&self, headers: &http::HeaderMap) -> bool {
        let ok = headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION);
        // Return only true if the SSE header is specified and does not contain the SSE-KMS value
        ok && !header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION).eq_ignore_ascii_case(xhttp::AMZ_ENCRYPTION_KMS)
    }

    // IsEncrypted returns true if the object metadata indicates
    // that the object was uploaded using SSE-S3.
    fn is_encrypted(&self, metadata: &HashMap<String, String>) -> bool {
        if metadata.contains_key(META_SEALED_KEY_S3) {
            return true;
        }
        false
    }
}

impl Sses3 {
    // ParseHTTP parses the SSE-S3 related HTTP headers and checks
    // whether they contain valid values.
    pub fn parse_http(&self, headers: &http::HeaderMap) -> Result<()> {
        if header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION) != xhttp::AMZ_ENCRYPTION_AES {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionMethod).into());
        }
        Ok(())
    }

    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using KMS and returns the decrypted object
    // key.
    pub async fn unseal_object_key(&self, k: Option<&kms::KMS>, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        self.unseal_stored_object_key(k, metadata, bucket, object).await
    }

    // unsealObjectKey unseals one object key; the listing request's cancellation is checked by the callers.
    // Keep the existing single-object API for callers without a request context.
    pub(crate) async fn unseal_stored_object_key(&self, k: Option<&kms::KMS>, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let mut key = ObjectKey::default();
        let Some(k) = k else {
            return Err(errorf("KMS not configured".to_string()).into());
        };
        let (key_id, kms_key, sealed_key) = self.parse_metadata(metadata)?;
        let mut assoc = kms::Context::default();
        assoc.insert(bucket.to_string(), path_join(&[bucket, object]));
        let unseal_key = k.decrypt(&kms::DecryptRequest {
            name: key_id,
            ciphertext: kms_key,
            associated_data: assoc, ..Default::default()
        }).await?;
        key.unseal(&unseal_key, &sealed_key, &self.string(), ObjectPath { bucket, object })?;
        Ok(key)
    }

    // UnsealObjectsKeys extracts and decrypts all sealed object keys
    // from the metadata using the KMS and returns the decrypted object
    // keys.
    //
    // The metadata, buckets and objects slices must have the same length.
    pub async fn unseal_object_keys(&self, ctx: CancellationToken, k: Option<&kms::KMS>, batch: SealedBatch<'_>) -> Result<Vec<ObjectKey>> {
        let SealedBatch { metadata, buckets, objects } = batch;
        if k.is_none() {
            return Err(errorf("KMS not configured".to_string()).into());
        }

        if metadata.len() != buckets.len() || metadata.len() != objects.len() {
            return Err(errorf(format!("invalid metadata/object count: {} != {} != {}", metadata.len(), buckets.len(), objects.len())).into());
        }
        let mut keys: Vec<ObjectKey> = Vec::with_capacity(metadata.len());
        for i in 0..metadata.len() {
            if ctx.is_cancelled() {
                return Err(anyhow!("context canceled"));
            }
            let key = self.unseal_stored_object_key(k, &metadata[i], &buckets[i], &objects[i]).await?;
            keys.push(key);
        }
        if ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }
        Ok(keys)
    }

    // CreateMetadata encodes the sealed object key into the metadata and returns
    // the modified metadata. If the keyID and the kmsKey is not empty it encodes
    // both into the metadata as well. It allocates a new metadata map if metadata
    // is nil.
    pub fn create_metadata(&self, metadata: Option<HashMap<String, String>>, key_id: &str, kms_key: &[u8], sealed_key: &SealedKey) -> HashMap<String, String> {
        seal_metadata(metadata, "SSE-S3", META_SEALED_KEY_S3, sealed_key, KmsDataKey { key_id, ciphertext: kms_key })
    }

    // ParseMetadata extracts all SSE-S3 related values from the object metadata
    // and checks whether they are well-formed. It returns the sealed object key
    // on success. If the metadata contains both, a KMS master key ID and a sealed
    // KMS data key it returns both. If the metadata does not contain neither a
    // KMS master key ID nor a sealed KMS data key it returns an empty keyID and
    // KMS data key. Otherwise, it returns an error.
    pub fn parse_metadata(&self, metadata: &HashMap<String, String>) -> Result<(String, Vec<u8>, SealedKey)> {
        parse_sealed_metadata(metadata, META_SEALED_KEY_S3, "SSE-S3")
    }
}

//! PORT OF go-src/internal/crypto/sse-c.go (158 lines)
#![warn(unused_must_use)]
use crate::internal::crypto::metadata;
use crate::internal::crypto::error::{SseError, errorf};
use crate::internal::crypto::header::CUSTOMER_KEY_HEADERS;
use crate::internal::crypto::key::{ObjectKey, SealedKey};
use crate::internal::crypto::metadata::{META_ALGORITHM, META_IV, META_SEALED_KEY_SSEC, is_encrypted};
use crate::internal::crypto::sse::{
    INSECURE_SEAL_ALGORITHM, SEAL_ALGORITHM, Type, decode_sealed_key, is_requested,
    unseal_stored_object_key,
};
use base64::Engine as _;
use crate::internal::crypto::sse::Type as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::internal::logger;

pub struct Ssec {}

// SSEC represents AWS SSE-C. It provides functionality to handle
// SSE-C requests.
pub static SSEC: Ssec = Ssec {};

// String returns the SSE domain as string. For SSE-C the
// domain is "SSE-C".
impl Type for Ssec {
    fn string(&self) -> String {
        "SSE-C".to_string()
    }

    // IsRequested returns true if the HTTP headers contains
    // at least one SSE-C header. SSE-C copy headers are ignored.
    fn is_requested(&self, headers: &http::HeaderMap) -> bool {
        CUSTOMER_KEY_HEADERS.is_requested(headers)
    }

    // IsEncrypted returns true if the metadata contains an SSE-C
    // entry indicating that the object has been encrypted using
    // SSE-C.
    fn is_encrypted(&self, metadata: &HashMap<String, String>) -> bool {
        metadata.contains_key(META_SEALED_KEY_SSEC)
    }
}

impl Ssec {
    // ParseHTTP parses the SSE-C headers and returns the SSE-C client key
    // on success. SSE-C copy headers are ignored.
    pub fn parse_http(&self, headers: &http::HeaderMap) -> Result<[u8; 32]> {
        CUSTOMER_KEY_HEADERS.parse(headers)
    }

    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using the SSE-C client key of the HTTP headers
    // and returns the decrypted object key.
    pub fn unseal_object_key(&self, headers: &http::HeaderMap, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let client_key = self.parse_http(headers)?;
        unseal_stored_object_key(&client_key[..], metadata, bucket, object)
    }

    // CreateMetadata encodes the sealed key into the metadata
    // and returns the modified metadata. It allocates a new
    // metadata map if metadata is nil.
    pub fn create_metadata(&self, metadata: Option<HashMap<String, String>>, sealed_key: &SealedKey) -> HashMap<String, String> {
        if sealed_key.algorithm != SEAL_ALGORITHM {
            logger::critical_if(&GLOBAL_CONTEXT, anyhow::Error::from(errorf(format!("The seal algorithm '{}' is invalid for SSE-C", sealed_key.algorithm))), &[]);
        }

        let mut metadata = metadata.unwrap_or_else(|| HashMap::with_capacity(3));
        metadata.insert(META_ALGORITHM.to_string(), SEAL_ALGORITHM.to_string());
        metadata.insert(META_IV.to_string(), base64::engine::general_purpose::STANDARD.encode(sealed_key.iv));
        metadata.insert(META_SEALED_KEY_SSEC.to_string(), base64::engine::general_purpose::STANDARD.encode(sealed_key.key));
        metadata
    }

    // ParseMetadata extracts all SSE-C related values from the object metadata
    // and checks whether they are well-formed. It returns the sealed object key
    // on success.
    pub fn parse_metadata(&self, metadata: &HashMap<String, String>) -> Result<SealedKey> {
        // Extract all required values from object metadata
        let Some(b64_iv) = metadata.get(META_IV) else {
            return Err(anyhow::Error::new(SseError::MissingInternalIV).into());
        };
        let Some(algorithm) = metadata.get(META_ALGORITHM) else {
            return Err(anyhow::Error::new(SseError::MissingInternalSealAlgorithm).into());
        };
        let Some(b64_sealed_key) = metadata.get(META_SEALED_KEY_SSEC) else {
            return Err(errorf("The object metadata is missing the internal sealed key for SSE-C".to_string()).into());
        };

        // Check whether all extracted values are well-formed
        decode_sealed_key(b64_iv, algorithm, b64_sealed_key, "SSE-C", &[SEAL_ALGORITHM, INSECURE_SEAL_ALGORITHM])
    }
}

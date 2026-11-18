//! PORT OF go-src/internal/crypto/sse-c.go (158 lines)
#![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::logger;
use md5::{Digest as _, Md5};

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
        if headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM) {
            return true;
        }
        if headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY) {
            return true;
        }
        if headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5) {
            return true;
        }
        false
    }

    // IsEncrypted returns true if the metadata contains an SSE-C
    // entry indicating that the object has been encrypted using
    // SSE-C.
    fn is_encrypted(&self, metadata: &HashMap<String, String>) -> bool {
        if metadata.contains_key(META_SEALED_KEY_SSEC) {
            return true;
        }
        false
    }
}

impl Ssec {
    // ParseHTTP parses the SSE-C headers and returns the SSE-C client key
    // on success. SSE-C copy headers are ignored.
    pub fn parse_http(&self, headers: &http::HeaderMap) -> Result<[u8; 32]> {
        let mut key = [0u8; 32];
        if header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM) != xhttp::AMZ_ENCRYPTION_AES {
            return Err(anyhow::Error::new(SseError::InvalidCustomerAlgorithm).into());
        }
        if header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKey).into());
        }
        if header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKeyMD5).into());
        }

        let client_key = base64::engine::general_purpose::STANDARD.decode(header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY));
        let client_key = match client_key {
            Ok(k) if k.len() == 32 => k, // The client key must be 256 bits long
            _ => return Err(anyhow::Error::new(SseError::InvalidCustomerKey).into()),
        };
        let key_md5 = base64::engine::general_purpose::STANDARD.decode(header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5));
        let md5_sum = Md5::digest(&client_key);
        match key_md5 {
            Ok(key_md5) if md5_sum.as_slice() == key_md5.as_slice() => {}
            _ => return Err(anyhow::Error::new(SseError::CustomerKeyMD5Mismatch).into()),
        }
        key.copy_from_slice(&client_key);
        Ok(key)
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
        let mut sealed_key = SealedKey::default();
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
        let iv = match base64::engine::general_purpose::STANDARD.decode(b64_iv) {
            Ok(iv) if iv.len() == 32 => iv,
            _ => return Err(anyhow::Error::new(SseError::InvalidInternalIV).into()),
        };
        if algorithm != SEAL_ALGORITHM && algorithm != INSECURE_SEAL_ALGORITHM {
            return Err(anyhow::Error::new(SseError::InvalidInternalSealAlgorithm).into());
        }
        let encrypted_key = match base64::engine::general_purpose::STANDARD.decode(b64_sealed_key) {
            Ok(k) if k.len() == 64 => k,
            _ => return Err(errorf("The internal sealed key for SSE-C is invalid".to_string()).into()),
        };

        sealed_key.algorithm = algorithm.clone();
        sealed_key.iv.copy_from_slice(&iv);
        sealed_key.key.copy_from_slice(&encrypted_key);
        Ok(sealed_key)
    }
}

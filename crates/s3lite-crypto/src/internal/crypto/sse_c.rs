//! PORT OF go-src/internal/crypto/sse-c.go (158 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::global_context::GlobalContext;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::logger;
use base64::Engine as _;
use md5::{Digest as _, Md5};

pub struct ssec {}

// SSEC represents AWS SSE-C. It provides functionality to handle
// SSE-C requests.
pub static SSEC: ssec = ssec {};

// String returns the SSE domain as string. For SSE-C the
// domain is "SSE-C".
impl Type for ssec {
    fn String(&self) -> String {
        "SSE-C".to_string()
    }

    // IsRequested returns true if the HTTP headers contains
    // at least one SSE-C header. SSE-C copy headers are ignored.
    fn IsRequested(&self, h: &crate::vendor::net_http::Header) -> bool {
        if h.contains_key(xhttp::AmzServerSideEncryptionCustomerAlgorithm) {
            return true;
        }
        if h.contains_key(xhttp::AmzServerSideEncryptionCustomerKey) {
            return true;
        }
        if h.contains_key(xhttp::AmzServerSideEncryptionCustomerKeyMD5) {
            return true;
        }
        false
    }

    // IsEncrypted returns true if the metadata contains an SSE-C
    // entry indicating that the object has been encrypted using
    // SSE-C.
    fn IsEncrypted(&self, metadata: &HashMap<String, String>) -> bool {
        if metadata.contains_key(MetaSealedKeySSEC) {
            return true;
        }
        false
    }
}

impl ssec {
    // ParseHTTP parses the SSE-C headers and returns the SSE-C client key
    // on success. SSE-C copy headers are ignored.
    pub fn ParseHTTP(&self, h: &crate::vendor::net_http::Header) -> Result<[u8; 32]> {
        let mut key = [0u8; 32];
        if headerGet(h, xhttp::AmzServerSideEncryptionCustomerAlgorithm) != xhttp::AmzEncryptionAES {
            return Err(anyhow::Error::new(SseError::InvalidCustomerAlgorithm).into());
        }
        if headerGet(h, xhttp::AmzServerSideEncryptionCustomerKey) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKey).into());
        }
        if headerGet(h, xhttp::AmzServerSideEncryptionCustomerKeyMD5) == "" {
            return Err(anyhow::Error::new(SseError::MissingCustomerKeyMD5).into());
        }

        let clientKey = base64::engine::general_purpose::STANDARD.decode(headerGet(h, xhttp::AmzServerSideEncryptionCustomerKey));
        let clientKey = match clientKey {
            Ok(k) if k.len() == 32 => k, // The client key must be 256 bits long
            _ => return Err(anyhow::Error::new(SseError::InvalidCustomerKey).into()),
        };
        let keyMD5 = base64::engine::general_purpose::STANDARD.decode(headerGet(h, xhttp::AmzServerSideEncryptionCustomerKeyMD5));
        let md5Sum = Md5::digest(&clientKey);
        match keyMD5 {
            Ok(keyMD5) if md5Sum.as_slice() == keyMD5.as_slice() => {}
            _ => return Err(anyhow::Error::new(SseError::CustomerKeyMD5Mismatch).into()),
        }
        key.copy_from_slice(&clientKey);
        Ok(key)
    }

    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using the SSE-C client key of the HTTP headers
    // and returns the decrypted object key.
    pub fn UnsealObjectKey(&self, h: &crate::vendor::net_http::Header, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let clientKey = self.ParseHTTP(h)?;
        unsealObjectKey(&clientKey[..], metadata, bucket, object)
    }

    // CreateMetadata encodes the sealed key into the metadata
    // and returns the modified metadata. It allocates a new
    // metadata map if metadata is nil.
    pub fn CreateMetadata(&self, metadata: Option<HashMap<String, String>>, sealedKey: &SealedKey) -> HashMap<String, String> {
        if sealedKey.Algorithm != SealAlgorithm {
            logger::CriticalIf(&GlobalContext, anyhow::Error::from(Errorf(format!("The seal algorithm '{}' is invalid for SSE-C", sealedKey.Algorithm))), &[]);
        }

        let mut metadata = match metadata {
            None => HashMap::with_capacity(3),
            Some(m) => m,
        };
        metadata.insert(MetaAlgorithm.to_string(), SealAlgorithm.to_string());
        metadata.insert(MetaIV.to_string(), base64::engine::general_purpose::STANDARD.encode(&sealedKey.IV));
        metadata.insert(MetaSealedKeySSEC.to_string(), base64::engine::general_purpose::STANDARD.encode(&sealedKey.Key));
        metadata
    }

    // ParseMetadata extracts all SSE-C related values from the object metadata
    // and checks whether they are well-formed. It returns the sealed object key
    // on success.
    pub fn ParseMetadata(&self, metadata: &HashMap<String, String>) -> Result<SealedKey> {
        let mut sealedKey = SealedKey::default();
        // Extract all required values from object metadata
        let b64IV = match metadata.get(MetaIV) {
            Some(v) => v,
            None => return Err(anyhow::Error::new(SseError::MissingInternalIV).into()),
        };
        let algorithm = match metadata.get(MetaAlgorithm) {
            Some(v) => v,
            None => return Err(anyhow::Error::new(SseError::MissingInternalSealAlgorithm).into()),
        };
        let b64SealedKey = match metadata.get(MetaSealedKeySSEC) {
            Some(v) => v,
            None => return Err(Errorf("The object metadata is missing the internal sealed key for SSE-C".to_string()).into()),
        };

        // Check whether all extracted values are well-formed
        let iv = match base64::engine::general_purpose::STANDARD.decode(b64IV) {
            Ok(iv) if iv.len() == 32 => iv,
            _ => return Err(anyhow::Error::new(SseError::InvalidInternalIV).into()),
        };
        if algorithm != SealAlgorithm && algorithm != InsecureSealAlgorithm {
            return Err(anyhow::Error::new(SseError::InvalidInternalSealAlgorithm).into());
        }
        let encryptedKey = match base64::engine::general_purpose::STANDARD.decode(b64SealedKey) {
            Ok(k) if k.len() == 64 => k,
            _ => return Err(Errorf("The internal sealed key for SSE-C is invalid".to_string()).into()),
        };

        sealedKey.Algorithm = algorithm.clone();
        sealedKey.IV.copy_from_slice(&iv);
        sealedKey.Key.copy_from_slice(&encryptedKey);
        Ok(sealedKey)
    }
}

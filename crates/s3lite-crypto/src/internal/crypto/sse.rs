//! PORT OF go-src/internal/crypto/sse.go (130 lines)
#![warn(unused_must_use)]
use crate::internal::crypto::{key, metadata};
use crate::internal::crypto::error::{SseError, errorf};
use crate::internal::crypto::header::SsecCopy;
use crate::internal::crypto::key::{ObjectKey, ObjectPath, SealedKey};
use crate::internal::crypto::metadata::{META_ALGORITHM, META_DATA_ENCRYPTION_KEY, META_IV, META_KEY_ID, is_encrypted};
use crate::internal::crypto::sse_c::{SSEC, Ssec};
use crate::internal::crypto::sse_kms::{KmsDataKey, S3KMS, Ssekms};
use crate::internal::crypto::sse_s3::{S3, Sses3};
use base64::Engine as _;
use crate::internal::crypto::sse::Type as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::internal::logger;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;

// SealAlgorithm is the encryption/sealing algorithm used to derive & seal
// the key-encryption-key and to en/decrypt the object data.
pub const SEAL_ALGORITHM: &str = "DAREv2-HMAC-SHA256";

// InsecureSealAlgorithm is the legacy encryption/sealing algorithm used
// to derive & seal the key-encryption-key and to en/decrypt the object data.
// This algorithm should not be used for new objects because its key derivation
// is not optimal. See: upstream issue 6121
pub const INSECURE_SEAL_ALGORITHM: &str = "DARE-SHA256";

// Type represents an AWS SSE type:
//   - SSE-C
//   - SSE-S3
//   - SSE-KMS
pub trait Type: Send + Sync {
    // fmt.Stringer
    fn string(&self) -> String;

    fn is_requested(&self, headers: &http::HeaderMap) -> bool;
    fn is_encrypted(&self, metadata: &HashMap<String, String>) -> bool;
}

// IsRequested returns true and the SSE Type if the HTTP headers
// indicate that some form server-side encryption is requested.
//
// If no SSE headers are present then IsRequested returns false
// and no Type.
pub fn is_requested(headers: &http::HeaderMap) -> (Option<&'static dyn Type>, bool) {
    if S3.is_requested(headers) {
        (Some(&S3), true)
    } else if S3KMS.is_requested(headers) {
        (Some(&S3KMS), true)
    } else if SSEC.is_requested(headers) {
        (Some(&SSEC), true)
    } else {
        (None, false)
    }
}

// Requested returns whether any type of encryption is requested.
pub fn requested(headers: &http::HeaderMap) -> bool {
    S3.is_requested(headers) || S3KMS.is_requested(headers) || SSEC.is_requested(headers)
}

// checkKeyPairConsistent fails if only one of the KMS key ID and the sealed KMS data key is present.
//
// There are two possibilities:
// - We use a KMS -> There must be a key ID and a KMS data key.
// - We use a K/V -> There must be no key ID and no KMS data key.
// Otherwise, the metadata is corrupted.
fn check_key_pair_consistent(id_present: bool, kms_key_present: bool) -> Result<()> {
    if !id_present && kms_key_present {
        return Err(errorf("The object metadata is missing the internal KMS key-ID for SSE-S3".to_string()).into());
    }
    if id_present && !kms_key_present {
        return Err(errorf("The object metadata is missing the internal sealed KMS data key for SSE-S3".to_string()).into());
    }
    Ok(())
}

// decodeSealedKey checks whether the extracted IV, algorithm and sealed key are well-formed
// and assembles them into a SealedKey. The domain names the SSE type in the error text.
pub(super) fn decode_sealed_key(b64_iv: &str, algorithm: &str, b64_sealed_key: &str, domain: &str, accepted_algorithms: &[&str]) -> Result<SealedKey> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let Some(iv) = b64.decode(b64_iv).ok().and_then(|iv| <[u8; 32]>::try_from(iv).ok()) else {
        return Err(anyhow::Error::new(SseError::InvalidInternalIV));
    };
    if !accepted_algorithms.contains(&algorithm) {
        return Err(anyhow::Error::new(SseError::InvalidInternalSealAlgorithm));
    }
    let Some(key) = b64.decode(b64_sealed_key).ok().and_then(|key| <[u8; 64]>::try_from(key).ok()) else {
        return Err(errorf(format!("The internal sealed key for {} is invalid", domain)).into());
    };
    Ok(SealedKey { key, iv, algorithm: algorithm.to_string() })
}

// sealMetadata adds the entries of a sealed object key of SSE-S3 or SSE-KMS to `metadata` (a new map when there is none):
// IV, seal algorithm, the sealed key under `sealed_key_name` and, when a KMS sealed the key, its key ID and data key.
//
// It panics (`CriticalIf`) for a seal algorithm other than SealAlgorithm and for exactly one of key ID / sealed data key.
pub(super) fn seal_metadata(metadata: Option<HashMap<String, String>>, domain: &str, sealed_key_name: &str, sealed_key: &SealedKey, data_key: KmsDataKey<'_>) -> HashMap<String, String> {
    let KmsDataKey { key_id, ciphertext: kms_key } = data_key;
    if sealed_key.algorithm != SEAL_ALGORITHM {
        logger::critical_if(&GLOBAL_CONTEXT, anyhow::Error::from(errorf(format!("The seal algorithm '{}' is invalid for {}", sealed_key.algorithm, domain))), &[]);
    }

    // There are two possibilities:
    // - We use a KMS -> There must be a key ID and a KMS data key.
    // - We use a K/V -> There must be no key ID and no KMS data key.
    // Otherwise, the caller has a bug.
    if key_id == "" && kms_key.len() != 0 {
        logger::critical_if(&GLOBAL_CONTEXT, anyhow!("The key ID must not be empty if a KMS data key is present"), &[]);
    }
    if key_id != "" && kms_key.len() == 0 {
        logger::critical_if(&GLOBAL_CONTEXT, anyhow!("The KMS data key must not be empty if a key ID is present"), &[]);
    }

    let mut metadata = metadata.unwrap_or_else(|| HashMap::with_capacity(5));
    metadata.insert(META_ALGORITHM.to_string(), sealed_key.algorithm.clone());
    metadata.insert(META_IV.to_string(), base64::engine::general_purpose::STANDARD.encode(sealed_key.iv));
    metadata.insert(sealed_key_name.to_string(), base64::engine::general_purpose::STANDARD.encode(sealed_key.key));
    if !kms_key.is_empty() {
        // We are using a KMS -> store the key ID and the sealed KMS data key.
        metadata.insert(META_KEY_ID.to_string(), key_id.to_string());
        metadata.insert(META_DATA_ENCRYPTION_KEY.to_string(), base64::engine::general_purpose::STANDARD.encode(kms_key));
    }
    metadata
}

pub(super) fn parse_sealed_metadata(metadata: &HashMap<String, String>, sealed_key_name: &str, domain: &str) -> Result<(String, Vec<u8>, SealedKey)> {
    use base64::Engine as _;
    // Extract all required values from object metadata
    let Some(b64_iv) = metadata.get(META_IV) else {
        return Err(anyhow::Error::new(SseError::MissingInternalIV).into());
    };
    let Some(algorithm) = metadata.get(META_ALGORITHM) else {
        return Err(anyhow::Error::new(SseError::MissingInternalSealAlgorithm).into());
    };
    let Some(b64_sealed_key) = metadata.get(sealed_key_name) else {
        return Err(errorf("The object metadata is missing the internal sealed key for SSE-S3".to_string()).into());
    };
    let key_id_opt = metadata.get(META_KEY_ID);
    let b64_kms_sealed_key_opt = metadata.get(META_DATA_ENCRYPTION_KEY);
    check_key_pair_consistent(key_id_opt.is_some(), b64_kms_sealed_key_opt.is_some())?;

    let sealed_key = decode_sealed_key(b64_iv, algorithm, b64_sealed_key, domain, &[SEAL_ALGORITHM])?;
    // We are using a KMS -> parse the sealed KMS data key.
    let kms_key = b64_kms_sealed_key_opt
        .map(|b64| base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| errorf(format!("The internal sealed KMS data key for {} is invalid", domain))))
        .transpose()?
        .unwrap_or_default();
    Ok((key_id_opt.cloned().unwrap_or_default(), kms_key, sealed_key))
}

impl SsecCopy {
    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using the SSE-Copy client key of the HTTP headers
    // and returns the decrypted object key.
    pub fn unseal_object_key(&self, headers: &http::HeaderMap, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let client_key = self.parse_http(headers)?;
        unseal_stored_object_key(&client_key[..], metadata, bucket, object)
    }
}

// unsealObjectKey decrypts and returns the sealed object key
// from the metadata using the SSE-C client key.
pub(crate) fn unseal_stored_object_key(client_key: &[u8], metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
    let mut key = ObjectKey::default();
    let sealed_key = SSEC.parse_metadata(metadata)?;
    key.unseal(client_key, &sealed_key, &SSEC.string(), ObjectPath { bucket, object })?;
    Ok(key)
}

// Go compares the `Type` interface value against the package level singletons
// (`kind == crypto.S3`); here the interface value is `Option<&dyn Type>` and the singletons are
// distinct unit structs, so equality is "same variant" (compared through Type.String()).
macro_rules! impl_type_eq {
    ($($t:ty),* $(,)?) => {$(
        impl<'a> PartialEq<$t> for Option<&'a dyn Type> {
            fn eq(&self, other: &$t) -> bool {
                match self {
                    Some(k) => k.string() == Type::string(other),
                    None => false,
                }
            }
        }
    )*};
}
impl_type_eq!(Sses3, Ssekms, Ssec);

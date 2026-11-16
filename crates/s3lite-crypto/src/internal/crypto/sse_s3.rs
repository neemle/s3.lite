//! PORT OF go-src/internal/crypto/sse-s3.go (221 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::global_context::GlobalContext;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::internal::logger;
use base64::Engine as _;
use tokio_util::sync::CancellationToken;

pub struct sses3 {}

// S3 represents AWS SSE-S3. It provides functionality to handle
// SSE-S3 requests.
pub static S3: sses3 = sses3 {};

impl Type for sses3 {
    // String returns the SSE domain as string. For SSE-S3 the
    // domain is "SSE-S3".
    fn String(&self) -> String {
        "SSE-S3".to_string()
    }

    fn IsRequested(&self, h: &crate::vendor::net_http::Header) -> bool {
        let ok = h.contains_key(xhttp::AmzServerSideEncryption);
        // Return only true if the SSE header is specified and does not contain the SSE-KMS value
        ok && !headerGet(h, xhttp::AmzServerSideEncryption).eq_ignore_ascii_case(xhttp::AmzEncryptionKMS)
    }

    // IsEncrypted returns true if the object metadata indicates
    // that the object was uploaded using SSE-S3.
    fn IsEncrypted(&self, metadata: &HashMap<String, String>) -> bool {
        if metadata.contains_key(MetaSealedKeyS3) {
            return true;
        }
        false
    }
}

impl sses3 {
    // ParseHTTP parses the SSE-S3 related HTTP headers and checks
    // whether they contain valid values.
    pub fn ParseHTTP(&self, h: &crate::vendor::net_http::Header) -> Result<()> {
        if headerGet(h, xhttp::AmzServerSideEncryption) != xhttp::AmzEncryptionAES {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionMethod).into());
        }
        Ok(())
    }

    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using KMS and returns the decrypted object
    // key.
    pub async fn UnsealObjectKey(&self, k: Option<&kms::KMS>, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        self.unsealObjectKey(CancellationToken::new(), k, metadata, bucket, object).await
    }

    // unsealObjectKey carries the listing request's cancellation through the KMS.
    // Keep the existing single-object API for callers without a request context.
    pub async fn unsealObjectKey(&self, ctx: CancellationToken, k: Option<&kms::KMS>, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let mut key = ObjectKey::default();
        if ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }
        let k = match k {
            None => return Err(Errorf("KMS not configured".to_string()).into()),
            Some(k) => k,
        };
        let (keyID, kmsKey, sealedKey) = self.ParseMetadata(metadata)?;
        let mut assoc = kms::Context::default();
        assoc.insert(bucket.to_string(), path_Join(&[bucket, object]));
        let unsealKey = k.Decrypt(&kms::DecryptRequest {
            Name: keyID,
            Ciphertext: kmsKey,
            AssociatedData: assoc, ..Default::default()
        }).await?;
        key.Unseal(&unsealKey, &sealedKey, &self.String(), bucket, object)?;
        Ok(key)
    }

    // UnsealObjectsKeys extracts and decrypts all sealed object keys
    // from the metadata using the KMS and returns the decrypted object
    // keys.
    //
    // The metadata, buckets and objects slices must have the same length.
    pub async fn UnsealObjectKeys(&self, ctx: CancellationToken, k: Option<&kms::KMS>, metadata: &[HashMap<String, String>], buckets: &[String], objects: &[String]) -> Result<Vec<ObjectKey>> {
        if k.is_none() {
            return Err(Errorf("KMS not configured".to_string()).into());
        }

        if metadata.len() != buckets.len() || metadata.len() != objects.len() {
            return Err(Errorf(format!("invalid metadata/object count: {} != {} != {}", metadata.len(), buckets.len(), objects.len())).into());
        }
        let mut keys: Vec<ObjectKey> = Vec::with_capacity(metadata.len());
        for i in 0..metadata.len() {
            let key = self.unsealObjectKey(ctx.clone(), k, &metadata[i], &buckets[i], &objects[i]).await?;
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
    pub fn CreateMetadata(&self, metadata: Option<HashMap<String, String>>, keyID: &str, kmsKey: &[u8], sealedKey: &SealedKey) -> HashMap<String, String> {
        if sealedKey.Algorithm != SealAlgorithm {
            logger::CriticalIf(&GlobalContext, anyhow::Error::from(Errorf(format!("The seal algorithm '{}' is invalid for SSE-S3", sealedKey.Algorithm))), &[]);
        }

        // There are two possibilities:
        // - We use a KMS -> There must be non-empty key ID and a KMS data key.
        // - We use a K/V -> There must be no key ID and no KMS data key.
        // Otherwise, the caller has passed an invalid argument combination.
        if keyID == "" && kmsKey.len() != 0 {
            logger::CriticalIf(&GlobalContext, anyhow!("The key ID must not be empty if a KMS data key is present"), &[]);
        }
        if keyID != "" && kmsKey.len() == 0 {
            logger::CriticalIf(&GlobalContext, anyhow!("The KMS data key must not be empty if a key ID is present"), &[]);
        }

        let mut metadata = match metadata {
            None => HashMap::with_capacity(5),
            Some(m) => m,
        };

        metadata.insert(MetaAlgorithm.to_string(), sealedKey.Algorithm.clone());
        metadata.insert(MetaIV.to_string(), base64::engine::general_purpose::STANDARD.encode(&sealedKey.IV));
        metadata.insert(MetaSealedKeyS3.to_string(), base64::engine::general_purpose::STANDARD.encode(&sealedKey.Key));
        if kmsKey.len() > 0 && keyID != "" {
            // We use a KMS -> Store key ID and sealed KMS data key.
            metadata.insert(MetaKeyID.to_string(), keyID.to_string());
            metadata.insert(MetaDataEncryptionKey.to_string(), base64::engine::general_purpose::STANDARD.encode(kmsKey));
        }
        metadata
    }

    // ParseMetadata extracts all SSE-S3 related values from the object metadata
    // and checks whether they are well-formed. It returns the sealed object key
    // on success. If the metadata contains both, a KMS master key ID and a sealed
    // KMS data key it returns both. If the metadata does not contain neither a
    // KMS master key ID nor a sealed KMS data key it returns an empty keyID and
    // KMS data key. Otherwise, it returns an error.
    pub fn ParseMetadata(&self, metadata: &HashMap<String, String>) -> Result<(String, Vec<u8>, SealedKey)> {
        let mut kmsKey: Vec<u8> = Vec::new();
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
        let b64SealedKey = match metadata.get(MetaSealedKeyS3) {
            Some(v) => v,
            None => return Err(Errorf("The object metadata is missing the internal sealed key for SSE-S3".to_string()).into()),
        };

        // There are two possibilities:
        // - We use a KMS -> There must be a key ID and a KMS data key.
        // - We use a K/V -> There must be no key ID and no KMS data key.
        // Otherwise, the metadata is corrupted.
        let keyID_opt = metadata.get(MetaKeyID);
        let idPresent = keyID_opt.is_some();
        let keyID = keyID_opt.cloned().unwrap_or_default();
        let b64KMSSealedKey_opt = metadata.get(MetaDataEncryptionKey);
        let kmsKeyPresent = b64KMSSealedKey_opt.is_some();
        if !idPresent && kmsKeyPresent {
            return Err(Errorf("The object metadata is missing the internal KMS key-ID for SSE-S3".to_string()).into());
        }
        if idPresent && !kmsKeyPresent {
            return Err(Errorf("The object metadata is missing the internal sealed KMS data key for SSE-S3".to_string()).into());
        }

        // Check whether all extracted values are well-formed
        let iv = match base64::engine::general_purpose::STANDARD.decode(b64IV) {
            Ok(iv) if iv.len() == 32 => iv,
            _ => return Err(anyhow::Error::new(SseError::InvalidInternalIV).into()),
        };
        if algorithm != SealAlgorithm {
            return Err(anyhow::Error::new(SseError::InvalidInternalSealAlgorithm).into());
        }
        let encryptedKey = match base64::engine::general_purpose::STANDARD.decode(b64SealedKey) {
            Ok(k) if k.len() == 64 => k,
            _ => return Err(Errorf("The internal sealed key for SSE-S3 is invalid".to_string()).into()),
        };
        if idPresent && kmsKeyPresent {
            // We are using a KMS -> parse the sealed KMS data key.
            kmsKey = match base64::engine::general_purpose::STANDARD.decode(b64KMSSealedKey_opt.unwrap()) {
                Ok(k) => k,
                Err(_) => return Err(Errorf("The internal sealed KMS data key for SSE-S3 is invalid".to_string()).into()),
            };
        }

        sealedKey.Algorithm = algorithm.clone();
        sealedKey.IV.copy_from_slice(&iv);
        sealedKey.Key.copy_from_slice(&encryptedKey);
        Ok((keyID, kmsKey, sealedKey))
    }
}

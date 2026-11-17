//! PORT OF go-src/internal/crypto/sse-kms.go (259 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::global_context::GlobalContext;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::internal::logger;
use base64::Engine as _;

pub struct ssekms {}

// S3KMS represents AWS SSE-KMS. It provides functionality to
// handle SSE-KMS requests.
pub static S3KMS: ssekms = ssekms {};

impl Type for ssekms {
    // String returns the SSE domain as string. For SSE-KMS the
    // domain is "SSE-KMS".
    fn String(&self) -> String {
        "SSE-KMS".to_string()
    }

    // IsRequested returns true if the HTTP headers contains
    // at least one SSE-KMS header.
    fn IsRequested(&self, h: &http::HeaderMap) -> bool {
        if h.contains_key(xhttp::AmzServerSideEncryptionKmsID) {
            return true;
        }
        if h.contains_key(xhttp::AmzServerSideEncryptionKmsContext) {
            return true;
        }
        if h.contains_key(xhttp::AmzServerSideEncryption) {
            // Return only true if the SSE header is specified and does not contain the SSE-S3 value
            return headerGet(h, xhttp::AmzServerSideEncryption).to_uppercase() != xhttp::AmzEncryptionAES;
        }
        false
    }

    // IsEncrypted returns true if the object metadata indicates
    // that the object was uploaded using SSE-KMS.
    fn IsEncrypted(&self, metadata: &HashMap<String, String>) -> bool {
        if metadata.contains_key(MetaSealedKeyKMS) {
            return true;
        }
        false
    }
}

// parseContextHeader parses the base64-encoded JSON KMS context header, if present.
fn parseContextHeader(h: &http::HeaderMap) -> Result<Option<kms::Context>> {
    if !h.contains_key(xhttp::AmzServerSideEncryptionKmsContext) {
        return Ok(None);
    }
    let context: Vec<&str> = h.get_all(xhttp::AmzServerSideEncryptionKmsContext).iter().filter_map(|v| v.to_str().ok()).collect();
    let invalidContext = || kms::Error {
        Code: 400,
        APICode: "InvalidArgument",
        Err: "KMS context must be valid base64-encoded JSON with string values", Cause: None
    };
    if context.len() == 0 {
        return Err(invalidContext().into());
    }
    let Ok(b) = base64::engine::general_purpose::STANDARD.decode(context[0].as_bytes()) else {
        return Err(invalidContext().into());
    };
    // Persisting invalid UTF-8 replaces bytes and can collapse distinct
    // keys, changing the associated data needed to decrypt the object.
    if std::str::from_utf8(&b).is_err() {
        return Err(kms::Error {
            Code: 400,
            APICode: "InvalidArgument",
            Err: "KMS context must be valid UTF-8", Cause: None
        }.into());
    }

    // jsoniter.ConfigCompatibleWithStandardLibrary -> serde_json
    match serde_json::from_slice::<Option<kms::Context>>(&b) {
        Ok(c) => Ok(c),
        Err(_) => Err(invalidContext().into()),
    }
}

// parseContextMetadata parses the stored KMS context of the object metadata, if present.
fn parseContextMetadata(metadata: &HashMap<String, String>) -> Result<Option<kms::Context>> {
    let Some(b64Ctx) = metadata.get(MetaContext) else {
        return Ok(None);
    };
    let Ok(b) = base64::engine::general_purpose::STANDARD.decode(b64Ctx) else {
        return Err(Errorf("The internal KMS context is not base64-encoded".to_string()).into());
    };
    match serde_json::from_slice::<Option<kms::Context>>(&b) {
        Ok(c) => Ok(c),
        Err(err) => Err(ErrorfW(format!("The internal sealed KMS context is invalid {}", err), err.into()).into()),
    }
}

impl ssekms {
    // ParseHTTP parses the SSE-KMS headers and returns the SSE-KMS key ID
    // and the KMS context on success.
    pub fn ParseHTTP(&self, h: Option<&http::HeaderMap>) -> Result<(String, Option<kms::Context>)> {
        let Some(h) = h else {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionMethod).into());
        };

        let algorithm = headerGet(h, xhttp::AmzServerSideEncryption);
        if algorithm != xhttp::AmzEncryptionKMS {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionMethod).into());
        }

        let ctx = parseContextHeader(h)?;

        let keyID = headerGet(h, xhttp::AmzServerSideEncryptionKmsID);
        let spaces = keyID.starts_with(' ') || keyID.ends_with(' ');
        if spaces {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionKeyID).into());
        }
        Ok((keyID.strip_prefix(ARNPrefix).unwrap_or(&keyID).to_string(), ctx))
    }

    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using KMS and returns the decrypted object
    // key.
    pub async fn UnsealObjectKey(&self, k: Option<&kms::KMS>, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let mut key = ObjectKey::default();
        let Some(k) = k else {
            return Err(Errorf("KMS not configured".to_string()).into());
        };

        let (keyID, kmsKey, sealedKey, ctx) = self.ParseMetadata(metadata)?;
        let ctx = match ctx {
            None => {
                let mut c = kms::Context::default();
                c.insert(bucket.to_string(), path_Join(&[bucket, object]));
                c
            }
            Some(mut c) => {
                if !c.contains_key(bucket) {
                    c.insert(bucket.to_string(), path_Join(&[bucket, object]));
                }
                c
            }
        };
        let unsealKey = k.Decrypt(&kms::DecryptRequest {
            Name: keyID,
            Ciphertext: kmsKey,
            AssociatedData: ctx, ..Default::default()
        }).await?;
        key.Unseal(&unsealKey, &sealedKey, &self.String(), bucket, object)?;
        Ok(key)
    }

    // CreateMetadata encodes the sealed object key into the metadata and returns
    // the modified metadata. If the keyID and the kmsKey is not empty it encodes
    // both into the metadata as well. It allocates a new metadata map if metadata
    // is nil.
    pub fn CreateMetadata(&self, metadata: Option<HashMap<String, String>>, keyID: &str, kmsKey: &[u8], sealedKey: &SealedKey, ctx: &kms::Context) -> HashMap<String, String> {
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

        let mut metadata = metadata.unwrap_or_else(|| HashMap::with_capacity(5));

        metadata.insert(MetaAlgorithm.to_string(), sealedKey.Algorithm.clone());
        metadata.insert(MetaIV.to_string(), base64::engine::general_purpose::STANDARD.encode(sealedKey.IV));
        metadata.insert(MetaSealedKeyKMS.to_string(), base64::engine::general_purpose::STANDARD.encode(sealedKey.Key));
        if ctx.len() > 0 {
            let b = ctx.MarshalText().unwrap_or_default();
            metadata.insert(MetaContext.to_string(), base64::engine::general_purpose::STANDARD.encode(&b));
        }
        if kmsKey.len() > 0 && keyID != "" {
            // We use a KMS -> Store key ID and sealed KMS data key.
            metadata.insert(MetaKeyID.to_string(), keyID.to_string());
            metadata.insert(MetaDataEncryptionKey.to_string(), base64::engine::general_purpose::STANDARD.encode(kmsKey));
        }
        metadata
    }

    // ParseMetadata extracts all SSE-KMS related values from the object metadata
    // and checks whether they are well-formed. It returns the sealed object key
    // on success. If the metadata contains both, a KMS master key ID and a sealed
    // KMS data key it returns both. If the metadata does not contain neither a
    // KMS master key ID nor a sealed KMS data key it returns an empty keyID and
    // KMS data key. Otherwise, it returns an error.
    pub fn ParseMetadata(&self, metadata: &HashMap<String, String>) -> Result<(String, Vec<u8>, SealedKey, Option<kms::Context>)> {
        let (keyID, kmsKey, sealedKey) = parseSealedMetadata(metadata, MetaSealedKeyKMS, "SSE-KMS")?;
        let ctx = parseContextMetadata(metadata)?;
        Ok((keyID, kmsKey, sealedKey, ctx))
    }
}

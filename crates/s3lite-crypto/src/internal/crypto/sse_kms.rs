//! PORT OF go-src/internal/crypto/sse-kms.go (259 lines)
#![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::internal::logger;

pub struct Ssekms {}

// S3KMS represents AWS SSE-KMS. It provides functionality to
// handle SSE-KMS requests.
pub static S3KMS: Ssekms = Ssekms {};

// The KMS data key an object key is sealed with: the id of the KMS master key and the data key encrypted by it.
#[derive(Clone, Copy, Debug)]
pub struct KmsDataKey<'a> {
    pub key_id: &'a str,
    pub ciphertext: &'a [u8],
}

impl Type for Ssekms {
    // String returns the SSE domain as string. For SSE-KMS the
    // domain is "SSE-KMS".
    fn string(&self) -> String {
        "SSE-KMS".to_string()
    }

    // IsRequested returns true if the HTTP headers contains
    // at least one SSE-KMS header.
    fn is_requested(&self, headers: &http::HeaderMap) -> bool {
        if headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID) {
            return true;
        }
        if headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT) {
            return true;
        }
        if headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION) {
            // Return only true if the SSE header is specified and does not contain the SSE-S3 value
            return header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION).to_uppercase() != xhttp::AMZ_ENCRYPTION_AES;
        }
        false
    }

    // IsEncrypted returns true if the object metadata indicates
    // that the object was uploaded using SSE-KMS.
    fn is_encrypted(&self, metadata: &HashMap<String, String>) -> bool {
        if metadata.contains_key(META_SEALED_KEY_KMS) {
            return true;
        }
        false
    }
}

// parseContextHeader parses the base64-encoded JSON KMS context header, if present.
fn parse_context_header(headers: &http::HeaderMap) -> Result<Option<kms::Context>> {
    if !headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT) {
        return Ok(None);
    }
    let context: Vec<&str> = headers.get_all(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT).iter().filter_map(|value| value.to_str().ok()).collect();
    let invalid_context = || kms::Error {
        code: 400,
        api_code: "InvalidArgument",
        err: "KMS context must be valid base64-encoded JSON with string values", cause: None
    };
    if context.len() == 0 {
        return Err(invalid_context().into());
    }
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(context[0].as_bytes()) else {
        return Err(invalid_context().into());
    };
    // Persisting invalid UTF-8 replaces bytes and can collapse distinct
    // keys, changing the associated data needed to decrypt the object.
    if std::str::from_utf8(&decoded).is_err() {
        return Err(kms::Error {
            code: 400,
            api_code: "InvalidArgument",
            err: "KMS context must be valid UTF-8", cause: None
        }.into());
    }

    // jsoniter.ConfigCompatibleWithStandardLibrary -> serde_json
    match serde_json::from_slice::<Option<kms::Context>>(&decoded) {
        Ok(context) => Ok(context),
        Err(_) => Err(invalid_context().into()),
    }
}

// parseContextMetadata parses the stored KMS context of the object metadata, if present.
fn parse_context_metadata(metadata: &HashMap<String, String>) -> Result<Option<kms::Context>> {
    let Some(b64_ctx) = metadata.get(META_CONTEXT) else {
        return Ok(None);
    };
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64_ctx) else {
        return Err(errorf("The internal KMS context is not base64-encoded".to_string()).into());
    };
    match serde_json::from_slice::<Option<kms::Context>>(&decoded) {
        Ok(context) => Ok(context),
        Err(error) => Err(errorf_w(format!("The internal sealed KMS context is invalid {}", error), error.into()).into()),
    }
}

impl Ssekms {
    // ParseHTTP parses the SSE-KMS headers and returns the SSE-KMS key ID
    // and the KMS context on success.
    pub fn parse_http(&self, headers: Option<&http::HeaderMap>) -> Result<(String, Option<kms::Context>)> {
        let Some(headers) = headers else {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionMethod).into());
        };

        let algorithm = header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION);
        if algorithm != xhttp::AMZ_ENCRYPTION_KMS {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionMethod).into());
        }

        let ctx = parse_context_header(headers)?;

        let key_id = header_get(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID);
        let spaces = key_id.starts_with(' ') || key_id.ends_with(' ');
        if spaces {
            return Err(anyhow::Error::new(SseError::InvalidEncryptionKeyID).into());
        }
        Ok((key_id.strip_prefix(ARN_PREFIX).unwrap_or(&key_id).to_string(), ctx))
    }

    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using KMS and returns the decrypted object
    // key.
    pub async fn unseal_object_key(&self, k: Option<&kms::KMS>, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let mut key = ObjectKey::default();
        let Some(k) = k else {
            return Err(errorf("KMS not configured".to_string()).into());
        };

        let (key_id, kms_key, sealed_key, ctx) = self.parse_metadata(metadata)?;
        let ctx = match ctx {
            None => {
                let mut context = kms::Context::default();
                context.insert(bucket.to_string(), path_join(&[bucket, object]));
                context
            }
            Some(mut context) => {
                if !context.contains_key(bucket) {
                    context.insert(bucket.to_string(), path_join(&[bucket, object]));
                }
                context
            }
        };
        let unseal_key = k.decrypt(&kms::DecryptRequest {
            name: key_id,
            ciphertext: kms_key,
            associated_data: ctx, ..Default::default()
        }).await?;
        key.unseal(&unseal_key, &sealed_key, &self.string(), ObjectPath { bucket, object })?;
        Ok(key)
    }

    // CreateMetadata encodes the sealed object key into the metadata and returns
    // the modified metadata. If the keyID and the kmsKey is not empty it encodes
    // both into the metadata as well. It allocates a new metadata map if metadata
    // is nil.
    pub fn create_metadata(&self, metadata: Option<HashMap<String, String>>, data_key: KmsDataKey<'_>, sealed_key: &SealedKey, ctx: &kms::Context) -> HashMap<String, String> {
        let KmsDataKey { key_id, ciphertext: kms_key } = data_key;
        if sealed_key.algorithm != SEAL_ALGORITHM {
            logger::critical_if(&GLOBAL_CONTEXT, anyhow::Error::from(errorf(format!("The seal algorithm '{}' is invalid for SSE-S3", sealed_key.algorithm))), &[]);
        }

        // There are two possibilities:
        // - We use a KMS -> There must be non-empty key ID and a KMS data key.
        // - We use a K/V -> There must be no key ID and no KMS data key.
        // Otherwise, the caller has passed an invalid argument combination.
        if key_id == "" && kms_key.len() != 0 {
            logger::critical_if(&GLOBAL_CONTEXT, anyhow!("The key ID must not be empty if a KMS data key is present"), &[]);
        }
        if key_id != "" && kms_key.len() == 0 {
            logger::critical_if(&GLOBAL_CONTEXT, anyhow!("The KMS data key must not be empty if a key ID is present"), &[]);
        }

        let mut metadata = metadata.unwrap_or_else(|| HashMap::with_capacity(5));

        metadata.insert(META_ALGORITHM.to_string(), sealed_key.algorithm.clone());
        metadata.insert(META_IV.to_string(), base64::engine::general_purpose::STANDARD.encode(sealed_key.iv));
        metadata.insert(META_SEALED_KEY_KMS.to_string(), base64::engine::general_purpose::STANDARD.encode(sealed_key.key));
        if ctx.len() > 0 {
            let text = ctx.marshal_text().unwrap_or_default();
            metadata.insert(META_CONTEXT.to_string(), base64::engine::general_purpose::STANDARD.encode(&text));
        }
        if kms_key.len() > 0 && key_id != "" {
            // We use a KMS -> Store key ID and sealed KMS data key.
            metadata.insert(META_KEY_ID.to_string(), key_id.to_string());
            metadata.insert(META_DATA_ENCRYPTION_KEY.to_string(), base64::engine::general_purpose::STANDARD.encode(kms_key));
        }
        metadata
    }

    // ParseMetadata extracts all SSE-KMS related values from the object metadata
    // and checks whether they are well-formed. It returns the sealed object key
    // on success. If the metadata contains both, a KMS master key ID and a sealed
    // KMS data key it returns both. If the metadata does not contain neither a
    // KMS master key ID nor a sealed KMS data key it returns an empty keyID and
    // KMS data key. Otherwise, it returns an error.
    pub fn parse_metadata(&self, metadata: &HashMap<String, String>) -> Result<(String, Vec<u8>, SealedKey, Option<kms::Context>)> {
        let (key_id, kms_key, sealed_key) = parse_sealed_metadata(metadata, META_SEALED_KEY_KMS, "SSE-KMS")?;
        let ctx = parse_context_metadata(metadata)?;
        Ok((key_id, kms_key, sealed_key, ctx))
    }
}

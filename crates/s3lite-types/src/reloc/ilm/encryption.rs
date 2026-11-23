use s3lite_bucket_rules::internal::bucket::encryption as sse;
use serde::Deserialize;

// Encryption specifies encryption setting on restored bucket
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Encryption {
    #[serde(rename = "EncryptionType", default)]
    pub encryption_type: sse::Algorithm,
    #[serde(rename = "KMSContext", default)]
    pub kms_context: String,
    #[serde(rename = "KMSKeyId", default)]
    pub kms_key_id: String,
}

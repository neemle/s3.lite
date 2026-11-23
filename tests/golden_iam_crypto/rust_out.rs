use crate::b64;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize, Default)]
pub(super) struct RustOut {
    #[serde(rename = "configEnc")]
    #[serde(serialize_with = "b64::ser")]
    pub(super) config_enc: Vec<u8>,
    #[serde(rename = "configEncLegacy")]
    #[serde(serialize_with = "b64::ser")]
    pub(super) config_enc_legacy: Vec<u8>,
    #[serde(rename = "dekCiphertext")]
    #[serde(serialize_with = "b64::ser")]
    pub(super) dek_ciphertext: Vec<u8>,
    #[serde(rename = "dekPlaintext")]
    #[serde(serialize_with = "b64::ser")]
    pub(super) dek_plaintext: Vec<u8>,
    #[serde(rename = "s3Metadata")]
    pub(super) s3_metadata: HashMap<String, String>,
    #[serde(rename = "s3MetadataObjectKey")]
    #[serde(serialize_with = "b64::ser")]
    pub(super) s3_metadata_object_key: Vec<u8>,
    #[serde(rename = "sealedKey")]
    #[serde(serialize_with = "b64::ser")]
    pub(super) sealed_key: Vec<u8>,
    #[serde(rename = "sealedETag")]
    #[serde(serialize_with = "b64::ser")]
    pub(super) sealed_e_tag: Vec<u8>,
}

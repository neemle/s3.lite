use s3lite_api::internal::config as iamcfg;
use serde::{Deserialize, Serialize};
use s3lite_api::internal::{crypto, kms};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Vectors {
    #[serde(rename = "rootCred")]
    pub(super) root_cred: String,
    pub(super) plain: String,
    #[serde(rename = "kmsSecretKey")]
    pub(super) kms_secret_key: String,
    #[serde(rename = "iamObjPath")]
    pub(super) iam_obj_path: String,
    #[serde(rename = "madminAES")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) madmin_aes: Vec<u8>,
    #[serde(rename = "madminChaCha")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) madmin_cha_cha: Vec<u8>,
    #[serde(rename = "madminPBKDF2")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) madmin_pbkdf2: Vec<u8>,
    #[serde(rename = "madminBig")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) madmin_big: Vec<u8>,
    #[serde(rename = "configEnc")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) config_enc: Vec<u8>,
    #[serde(rename = "configEncLegacy")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) config_enc_legacy: Vec<u8>,
    #[serde(rename = "dekPlaintext")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) dek_plaintext: Vec<u8>,
    #[serde(rename = "dekCiphertext")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) dek_ciphertext: Vec<u8>,
    #[serde(rename = "dekLegacyJSON")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) dek_legacy_json: Vec<u8>,
    #[serde(rename = "dekLegacyPlain")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) dek_legacy_plain: Vec<u8>,
    #[serde(rename = "extKey")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) ext_key: Vec<u8>,
    #[serde(rename = "sealIV")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) seal_iv: Vec<u8>,
    #[serde(rename = "objectKey")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) object_key: Vec<u8>,
    #[serde(rename = "sealedKey")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) sealed_key: Vec<u8>,
    #[serde(rename = "sealDomain")]
    pub(super) seal_domain: String,
    #[serde(rename = "sealBucket")]
    pub(super) seal_bucket: String,
    #[serde(rename = "sealObject")]
    pub(super) seal_object: String,
    #[serde(rename = "sealedETag")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) sealed_e_tag: Vec<u8>,
    #[serde(rename = "plainETag")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) plain_e_tag: Vec<u8>,
    #[serde(rename = "partKey1")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) part_key1: Vec<u8>,
    #[serde(rename = "s3Metadata")]
    pub(super) s3_metadata: HashMap<String, String>,
    #[serde(rename = "s3MetadataObjectKey")]
    #[serde(deserialize_with = "b64::de")]
    pub(super) s3_metadata_object_key: Vec<u8>,
    #[serde(rename = "defaultPolicyNames")]
    pub(super) default_policy_names: Vec<String>,
    #[serde(rename = "defaultPolicies")]
    pub(super) default_policies: HashMap<String, serde_json::Value>,
}

use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

/// TierGCS represents the remote tier configuration for Google Cloud Storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierGCS {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "Creds", skip_serializing_if = "String::is_empty")]
    pub creds: String, // base64 encoding of credentials.json FIXME: unexport (?)
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
}

impl TierGCS {
/// GetCredentialJSON method returns the credentials JSON (base64 URL decoded `Creds`).
    pub fn get_credential_json(&self) -> Result<Vec<u8>> {
        Ok(base64::engine::general_purpose::URL_SAFE.decode(self.creds.as_bytes())?)
    }
}

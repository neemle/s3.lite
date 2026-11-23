use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

/// TierSrv represents the remote tier configuration for s3.lite object storage backend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierSrv {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "AccessKey", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "SecretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
}

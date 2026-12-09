use super::admin_rawjson;
use super::service_account_rules::{ensure_description, ensure_expiration, ensure_name};
use s3lite_time::Timestamp;
use anyhow::bail;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

/// UpdateServiceAccountReq is the request options of the edit service account admin call
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateServiceAccountReq {
    #[serde(rename = "newPolicy", with = "admin_rawjson", skip_serializing_if = "Vec::is_empty")]
    pub new_policy: Vec<u8>, // json.RawMessage
    #[serde(rename = "newSecretKey", skip_serializing_if = "String::is_empty")]
    pub new_secret_key: String,
    #[serde(rename = "newStatus", skip_serializing_if = "String::is_empty")]
    pub new_status: String,
    #[serde(rename = "newName", skip_serializing_if = "String::is_empty")]
    pub new_name: String,
    #[serde(rename = "newDescription", skip_serializing_if = "String::is_empty")]
    pub new_description: String,
    #[serde(rename = "newExpiration", skip_serializing_if = "Option::is_none")]
    pub new_expiration: Option<Timestamp>,
}

impl UpdateServiceAccountReq {
/// Validate validates the request fields.
    pub fn ensure_valid(&self) -> Result<()> {
        if self.new_status != "" && !["on", "off", "enabled", "disabled"].contains(&self.new_status.as_str()) {
            bail!("status must be either on or off");
        }
        ensure_name(&self.new_name)?;
        ensure_expiration(self.new_expiration)?;
        ensure_description(&self.new_description)
    }
}

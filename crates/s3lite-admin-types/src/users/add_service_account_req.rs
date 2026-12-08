use super::admin_rawjson;
use super::service_account_rules::ensure_description;
use s3lite_time::Timestamp;
use anyhow::bail;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Service accounts
// ---------------------------------------------------------------------------------------------

/// AddServiceAccountReq is the request options of the add service account admin call
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddServiceAccountReq {
    #[serde(rename = "policy", with = "admin_rawjson", skip_serializing_if = "Vec::is_empty")]
    pub policy: Vec<u8>, // json.RawMessage
    #[serde(rename = "targetUser", skip_serializing_if = "String::is_empty")]
    pub target_user: String,
    #[serde(rename = "accessKey")]
    pub access_key: String,
    #[serde(rename = "secretKey")]
    pub secret_key: String,
    // Deprecated: use description instead.
    #[serde(rename = "comment", skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(rename = "description", skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "expiration", skip_serializing_if = "Option::is_none")]
    pub expiration: Option<Timestamp>,
}

impl AddServiceAccountReq {
/// Validate validates the request fields.
    pub fn ensure_valid(&self) -> Result<()> {
        if self.name.chars().count() > 32 {
            bail!("name must be at most 32 characters");
        }
        let desc = if self.description.is_empty() { &self.comment } else { &self.description };
        ensure_description(desc)
    }
}

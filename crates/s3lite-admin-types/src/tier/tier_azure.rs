use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::tier::service_principal_auth::ServicePrincipalAuth;

// ---------------------------------------------------------------------------
// Per-backend configs
// ---------------------------------------------------------------------------

/// TierAzure represents the remote tier configuration for Azure Blob Storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierAzure {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "AccountName", skip_serializing_if = "String::is_empty")]
    pub account_name: String,
    #[serde(rename = "AccountKey", skip_serializing_if = "String::is_empty")]
    pub account_key: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
    #[serde(rename = "SPAuth")]
    pub sp_auth: ServicePrincipalAuth,
}

impl TierAzure {
/// IsSPEnabled returns true if all service principal details are provided
    pub fn is_sp_enabled(&self) -> bool {
        self.sp_auth.tenant_id != "" || self.sp_auth.client_id != "" || self.sp_auth.client_secret != ""
    }
}

use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Credentials updates
// ---------------------------------------------------------------------------

/// ServicePrincipalAuth holds fields for a successful SP authentication with Azure Blob storage
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServicePrincipalAuth {
    #[serde(rename = "TenantID", skip_serializing_if = "String::is_empty")]
    pub tenant_id: String,
    #[serde(rename = "ClientID", skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    #[serde(rename = "ClientSecret", skip_serializing_if = "String::is_empty")]
    pub client_secret: String,
}

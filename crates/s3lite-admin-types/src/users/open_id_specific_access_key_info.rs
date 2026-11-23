use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// Access keys (info / list)
// ---------------------------------------------------------------------------------------------

/// OpenIDSpecificAccessKeyInfo contains OpenID-specific information about an access key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenIDSpecificAccessKeyInfo {
    #[serde(rename = "configName")]
    pub config_name: String,
    #[serde(rename = "userID")]
    pub user_id: String,
    #[serde(rename = "userIDClaim")]
    pub user_id_claim: String,
    #[serde(rename = "displayName", skip_serializing_if = "String::is_empty")]
    pub display_name: String,
    #[serde(rename = "displayNameClaim", skip_serializing_if = "String::is_empty")]
    pub display_name_claim: String,
}

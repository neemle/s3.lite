use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// UserInfo / AddOrUpdateUserReq
// ---------------------------------------------------------------------------------------------

/// UserAuthType - user authentication type.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserAuthInfo {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(rename = "authServer", skip_serializing_if = "String::is_empty")]
    pub auth_server: String,
    #[serde(rename = "authServerUserID", skip_serializing_if = "String::is_empty")]
    pub auth_server_user_id: String,
}

use crate::AccountStatus;
use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// AddOrUpdateUserReq allows to update user details such as secret key and
/// account status.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddOrUpdateUserReq {
    #[serde(rename = "secretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "policy", skip_serializing_if = "String::is_empty")]
    pub policy: String,
    #[serde(rename = "status")]
    pub status: AccountStatus,
}

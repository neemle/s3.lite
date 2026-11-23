use crate::AccountStatus;
use crate::ser_go_time;
use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::user_auth_info::UserAuthInfo;

/// UserInfo carries information about long term users.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserInfo {
    #[serde(rename = "userAuthInfo", skip_serializing_if = "Option::is_none")]
    pub auth_info: Option<UserAuthInfo>,
    #[serde(rename = "secretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "policyName", skip_serializing_if = "String::is_empty")]
    pub policy_name: String,
    #[serde(rename = "status")]
    pub status: AccountStatus,
    #[serde(rename = "memberOf", skip_serializing_if = "Vec::is_empty")]
    pub member_of: Vec<String>,
    #[serde(rename = "updatedAt", serialize_with = "ser_go_time")]
    pub updated_at: Timestamp,
}

use super::admin_rawjson;
use crate::ser_go_time;
use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// Policies
// ---------------------------------------------------------------------------------------------

/// PolicyInfo contains information on a policy.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyInfo {
    #[serde(rename = "PolicyName")]
    pub policy_name: String,
    #[serde(rename = "Policy", with = "admin_rawjson")]
    pub policy: Vec<u8>, // json.RawMessage
    #[serde(rename = "CreateDate", serialize_with = "ser_go_time")]
    pub create_date: Timestamp,
    #[serde(rename = "UpdateDate", serialize_with = "ser_go_time")]
    pub update_date: Timestamp,
}

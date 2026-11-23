use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// InfoServiceAccountResp is the response body of the info service account call
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoServiceAccountResp {
    #[serde(rename = "parentUser")]
    pub parent_user: String,
    #[serde(rename = "accountStatus")]
    pub account_status: String,
    #[serde(rename = "impliedPolicy")]
    pub implied_policy: bool,
    #[serde(rename = "policy")]
    pub policy: String,
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "description", skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(rename = "expiration", skip_serializing_if = "Option::is_none")]
    pub expiration: Option<Timestamp>,
}

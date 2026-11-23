use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub(super) struct IAMErrPolicyEntityJson {
    #[serde(rename = "name")]
    pub(super) name: String,
    #[serde(rename = "policies")]
    pub(super) policies: Vec<String>,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub(super) error: String,
}

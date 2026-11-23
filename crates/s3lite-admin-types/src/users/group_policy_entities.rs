use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// GroupPolicyEntities - policy entities for a group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupPolicyEntities {
    #[serde(rename = "group")]
    pub group: String,
    #[serde(rename = "policies")]
    pub policies: Vec<String>,
}

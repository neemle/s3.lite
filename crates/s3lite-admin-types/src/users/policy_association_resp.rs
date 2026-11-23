use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// PolicyAssociationResp - result of a policy association request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyAssociationResp {
    #[serde(rename = "policiesAttached", skip_serializing_if = "Vec::is_empty")]
    pub policies_attached: Vec<String>,
    #[serde(rename = "policiesDetached", skip_serializing_if = "Vec::is_empty")]
    pub policies_detached: Vec<String>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
}

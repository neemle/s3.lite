use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// PolicyAssociationReq - request to attach/detach policies from/to a user or group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyAssociationReq {
    #[serde(rename = "policies")]
    pub policies: Vec<String>,
    // Exactly one of the following must be non-empty in a valid request.
    #[serde(rename = "user", skip_serializing_if = "String::is_empty")]
    pub user: String,
    #[serde(rename = "group", skip_serializing_if = "String::is_empty")]
    pub group: String,
    // Optional config name (OpenID).
    #[serde(rename = "configName", skip_serializing_if = "String::is_empty")]
    pub config_name: String,
}

impl PolicyAssociationReq {
// IsValid validates the request.
    pub fn is_valid(&self) -> Result<()> {
        if self.policies.is_empty() {
            bail!("no policy names were given");
        }
        for policy in self.policies.iter() {
            if policy == "" {
                bail!("an empty policy name was given");
            }
        }
        if self.user == "" && self.group == "" {
            bail!("no user or group association was given");
        }
        if self.user != "" && self.group != "" {
            bail!("either a group or a user association must be given, not both");
        }
        Ok(())
    }
}

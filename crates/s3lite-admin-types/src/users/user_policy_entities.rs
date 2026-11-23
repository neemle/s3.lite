use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::group_policy_entities::GroupPolicyEntities;

/// UserPolicyEntities - policy entities for a user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPolicyEntities {
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "policies")]
    pub policies: Option<Vec<String>>,
    #[serde(rename = "memberOfMappings", skip_serializing_if = "Option::is_none")]
    pub member_of_mappings: Option<Vec<GroupPolicyEntities>>,
}

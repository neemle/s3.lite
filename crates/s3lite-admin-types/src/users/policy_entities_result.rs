use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::user_policy_entities::UserPolicyEntities;
use crate::users::group_policy_entities::GroupPolicyEntities;
use crate::users::policy_entities::PolicyEntities;

/// PolicyEntitiesResult - contains response to a policy entities query.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolicyEntitiesResult {
    #[serde(rename = "timestamp")]
    pub timestamp: Timestamp,
    #[serde(rename = "userMappings", skip_serializing_if = "Vec::is_empty")]
    pub user_mappings: Vec<UserPolicyEntities>,
    #[serde(rename = "groupMappings", skip_serializing_if = "Vec::is_empty")]
    pub group_mappings: Vec<GroupPolicyEntities>,
    #[serde(rename = "policyMappings", skip_serializing_if = "Vec::is_empty")]
    pub policy_mappings: Vec<PolicyEntities>,
}

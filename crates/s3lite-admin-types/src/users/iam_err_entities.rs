use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::iam_err_entity::IAMErrEntity;
use crate::users::iam_err_policy_entity::IAMErrPolicyEntity;

/// IAMErrEntities - represents errored out IAM entities while importing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IAMErrEntities {
    // List of policy names
    #[serde(rename = "policies", skip_serializing_if = "Vec::is_empty")]
    pub policies: Vec<IAMErrEntity>,
    // List of user names
    #[serde(rename = "users", skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<IAMErrEntity>,
    // List of group names
    #[serde(rename = "groups", skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<IAMErrEntity>,
    // List of Service Account names
    #[serde(rename = "serviceAccounts", skip_serializing_if = "Vec::is_empty")]
    pub service_accounts: Vec<IAMErrEntity>,
    // List of user policies, each entry represents list of policies
    // applicable to the user
    #[serde(rename = "userPolicies", skip_serializing_if = "Vec::is_empty")]
    pub user_policies: Vec<IAMErrPolicyEntity>,
    // List of group policies, each entry represents list of policies
    // applicable to the group
    #[serde(rename = "groupPolicies", skip_serializing_if = "Vec::is_empty")]
    pub group_policies: Vec<IAMErrPolicyEntity>,
    // List of STS policies, each entry represents list of policies
    // applicable to the STS access key
    #[serde(rename = "stsPolicies", skip_serializing_if = "Vec::is_empty")]
    pub sts_policies: Vec<IAMErrPolicyEntity>,
}

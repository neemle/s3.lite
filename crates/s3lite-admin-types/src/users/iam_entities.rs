use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// IAM import / export
// ---------------------------------------------------------------------------------------------

/// IAMEntities - represents entities that can be added or removed by IAM import.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IAMEntities {
    // List of policy names
    #[serde(rename = "policies", skip_serializing_if = "Vec::is_empty")]
    pub policies: Vec<String>,
    // List of user names
    #[serde(rename = "users", skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<String>,
    // List of group names
    #[serde(rename = "groups", skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    // List of Service Account names
    #[serde(rename = "serviceAccounts", skip_serializing_if = "Vec::is_empty")]
    pub service_accounts: Vec<String>,
    // List of user policies, each entry in map represents list of policies
    // applicable to the user
    #[serde(rename = "userPolicies", skip_serializing_if = "Vec::is_empty")]
    pub user_policies: Vec<HashMap<String, Vec<String>>>,
    // List of group policies, each entry in map represents list of policies
    // applicable to the group
    #[serde(rename = "groupPolicies", skip_serializing_if = "Vec::is_empty")]
    pub group_policies: Vec<HashMap<String, Vec<String>>>,
    // List of STS policies, each entry in map represents list of policies
    // applicable to the STS access key
    #[serde(rename = "stsPolicies", skip_serializing_if = "Vec::is_empty")]
    pub sts_policies: Vec<HashMap<String, Vec<String>>>,
}

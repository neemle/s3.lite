use crate::domain::policy::policy::Decision::*;
use anyhow::anyhow;
use crate::domain::policy::constants_gen::default_policies;
use crate::domain::policy::decode::{DocumentDecoder, policy_from_json, policy_from_node};
use crate::domain::policy::gojson::{Dec, Node, decode_first, unmarshal_node};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{ALLOW, Action, DENY, ID, errorf};
use crate::prelude::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use crate::domain::kernel::set;
use std::io::Read;
use crate::domain::policy::policy::policies_parse::get_policies_from_claims;

/// Args - arguments to policy to check whether it is allowed. The JSON form (Go json tags) is what is sent to OPA and
/// authorization plugins.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Args {
    #[serde(rename = "account")]
    pub account_name: String,
    pub groups: Vec<String>,
    pub action: Action,
    #[serde(rename = "originalAction")]
    pub original_action: Action,
    #[serde(rename = "bucket")]
    pub bucket_name: String,
    #[serde(rename = "conditions")]
    pub condition_values: HashMap<String, Vec<String>>,
    #[serde(rename = "owner")]
    pub is_owner: bool,
    #[serde(rename = "object")]
    pub object_name: String,
    pub claims: HashMap<String, serde_json::Value>,
    /// only applies deny
    #[serde(rename = "denyOnly")]
    pub deny_only: bool,
}

impl Args {
/// GetPolicies returns the list of policies to be applied for this incoming request, extracting the
    /// information from JWT claims.
    pub fn get_policies(&self, policy_claim_name: &str) -> (set::StringSet, bool) {
        get_policies_from_claims(&self.claims, policy_claim_name)
    }

/// GetRoleArn returns the role ARN from JWT claims if present. Otherwise returns empty string.
    pub fn get_role_arn(&self) -> String {
        match self.claims.get("roleArn") {
            Some(serde_json::Value::String(text)) => text.clone(),
            _ => String::new(),
        }
    }
}

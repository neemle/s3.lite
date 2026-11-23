use serde::{Deserialize, Serialize};

/// SRGroupStatsSummary has status of group replication
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRGroupStatsSummary {
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String,
    #[serde(rename = "PolicyMismatch")]
    pub policy_mismatch: bool,
    #[serde(rename = "HasGroup")]
    pub has_group: bool,
    #[serde(rename = "GroupDescMismatch")]
    pub group_desc_mismatch: bool,
    #[serde(rename = "HasPolicyMapping")]
    pub has_policy_mapping: bool,
    #[serde(rename = "APIVersion")]
    pub api_version: String,
}

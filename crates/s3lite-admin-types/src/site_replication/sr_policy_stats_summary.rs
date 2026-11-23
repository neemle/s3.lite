use serde::{Deserialize, Serialize};

/// SRPolicyStatsSummary has status of policy replication
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRPolicyStatsSummary {
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String,
    #[serde(rename = "PolicyMismatch")]
    pub policy_mismatch: bool,
    #[serde(rename = "HasPolicy")]
    pub has_policy: bool,
    #[serde(rename = "APIVersion")]
    pub api_version: String,
}

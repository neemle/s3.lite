use serde::{Deserialize, Serialize};

/// SRUserStatsSummary has status of user replication
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRUserStatsSummary {
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String,
    #[serde(rename = "PolicyMismatch")]
    pub policy_mismatch: bool,
    #[serde(rename = "UserInfoMismatch")]
    pub user_info_mismatch: bool,
    #[serde(rename = "HasUser")]
    pub has_user: bool,
    #[serde(rename = "HasPolicyMapping")]
    pub has_policy_mapping: bool,
    #[serde(rename = "APIVersion")]
    pub api_version: String,
}

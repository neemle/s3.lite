use serde::{Deserialize, Serialize};

/// SRILMExpiryStatsSummary has status of ILM Expiry rules metadata replication
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRILMExpiryStatsSummary {
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String,
    #[serde(rename = "ILMExpiryRuleMismatch")]
    pub ilm_expiry_rule_mismatch: bool,
    #[serde(rename = "HasILMExpiryRules")]
    pub has_ilm_expiry_rules: bool,
    #[serde(rename = "APIVersion")]
    pub api_version: String,
}

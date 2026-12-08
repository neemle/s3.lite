use serde::{Deserialize, Serialize};
use crate::users::{GroupDesc, UserInfo};
use crate::nullable_map::WireMap;
use crate::site_replication::SRStateInfo;
use crate::site_replication::SRBucketInfo;
use crate::site_replication::SRPolicyMapping;
use crate::site_replication::SRIAMPolicy;
use crate::site_replication::ILMExpiryRule;

// ---------------------------------------------------------------------------------------------
// SRInfo / status
// ---------------------------------------------------------------------------------------------

/// SRInfo gets replication metadata for a site
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SRInfo {
    #[serde(rename = "Enabled")]
    pub enabled: bool,
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String,
    #[serde(rename = "Buckets")]
    pub buckets: WireMap<String, SRBucketInfo>, // map of bucket metadata info
    #[serde(rename = "Policies")]
    pub policies: WireMap<String, SRIAMPolicy>, // map of IAM policy name to content
    #[serde(rename = "UserPolicies")]
    pub user_policies: WireMap<String, SRPolicyMapping>, // map of username -> user policy mapping
    #[serde(rename = "UserInfoMap")]
    pub user_info_map: WireMap<String, UserInfo>, // map of user name to UserInfo
    #[serde(rename = "GroupDescMap")]
    pub group_desc_map: WireMap<String, GroupDesc>, // map of group name to GroupDesc
    #[serde(rename = "GroupPolicies")]
    pub group_policies: WireMap<String, SRPolicyMapping>, // map of groupname -> group policy mapping
    #[serde(rename = "ReplicationCfg")]
    pub replication_cfg: WireMap<String, serde_json::Value>, // map of bucket -> replication config (never populated by the server: always nil)
    #[serde(rename = "ILMExpiryRules")]
    pub ilm_expiry_rules: WireMap<String, ILMExpiryRule>, // map of ILM expiry rule ID -> rule
    #[serde(rename = "State")]
    pub state: SRStateInfo, // peer state
    #[serde(rename = "apiVersion", skip_serializing_if = "String::is_empty")]
    pub api_version: String,
}

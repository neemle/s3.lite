use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::sr_state_info::SRStateInfo;
use crate::site_replication::sr_bucket_info::SRBucketInfo;
use crate::site_replication::sr_policy_mapping::SRPolicyMapping;
use crate::site_replication::sriam_policy::SRIAMPolicy;
use crate::site_replication::ilm_expiry_rule::ILMExpiryRule;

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
    pub buckets: GoMap<String, SRBucketInfo>, // map of bucket metadata info
    #[serde(rename = "Policies")]
    pub policies: GoMap<String, SRIAMPolicy>, // map of IAM policy name to content
    #[serde(rename = "UserPolicies")]
    pub user_policies: GoMap<String, SRPolicyMapping>, // map of username -> user policy mapping
    #[serde(rename = "UserInfoMap")]
    pub user_info_map: GoMap<String, UserInfo>, // map of user name to UserInfo
    #[serde(rename = "GroupDescMap")]
    pub group_desc_map: GoMap<String, GroupDesc>, // map of group name to GroupDesc
    #[serde(rename = "GroupPolicies")]
    pub group_policies: GoMap<String, SRPolicyMapping>, // map of groupname -> group policy mapping
    #[serde(rename = "ReplicationCfg")]
    pub replication_cfg: GoMap<String, serde_json::Value>, // map of bucket -> replication config (never populated by the server: always nil)
    #[serde(rename = "ILMExpiryRules")]
    pub ilm_expiry_rules: GoMap<String, ILMExpiryRule>, // map of ILM expiry rule ID -> rule
    #[serde(rename = "State")]
    pub state: SRStateInfo, // peer state
    #[serde(rename = "apiVersion", skip_serializing_if = "String::is_empty")]
    pub api_version: String,
}

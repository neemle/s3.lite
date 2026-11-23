use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRBucketStatsSummary has status of bucket metadata replication
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRBucketStatsSummary {
    #[serde(rename = "DeploymentID")]
    pub deployment_id: String,
    #[serde(rename = "HasBucket")]
    pub has_bucket: bool,
    #[serde(rename = "BucketMarkedDeleted")]
    pub bucket_marked_deleted: bool,

    #[serde(rename = "TagMismatch")]
    pub tag_mismatch: bool,
    #[serde(rename = "VersioningConfigMismatch")]
    pub versioning_config_mismatch: bool,
    #[serde(rename = "OLockConfigMismatch")]
    pub o_lock_config_mismatch: bool,
    #[serde(rename = "PolicyMismatch")]
    pub policy_mismatch: bool,
    #[serde(rename = "SSEConfigMismatch")]
    pub sse_config_mismatch: bool,
    #[serde(rename = "ReplicationCfgMismatch")]
    pub replication_cfg_mismatch: bool,
    #[serde(rename = "QuotaCfgMismatch")]
    pub quota_cfg_mismatch: bool,
    #[serde(rename = "CorsCfgMismatch")]
    pub cors_cfg_mismatch: bool,

    #[serde(rename = "HasTagsSet")]
    pub has_tags_set: bool,
    #[serde(rename = "HasOLockConfigSet")]
    pub has_o_lock_config_set: bool,
    #[serde(rename = "HasPolicySet")]
    pub has_policy_set: bool,
    #[serde(rename = "HasSSECfgSet")]
    pub has_sse_cfg_set: bool,
    #[serde(rename = "HasReplicationCfg")]
    pub has_replication_cfg: bool,
    #[serde(rename = "HasQuotaCfgSet")]
    pub has_quota_cfg_set: bool,
    #[serde(rename = "HasCorsCfgSet")]
    pub has_cors_cfg_set: bool,
    #[serde(rename = "APIVersion")]
    pub api_version: String,
}

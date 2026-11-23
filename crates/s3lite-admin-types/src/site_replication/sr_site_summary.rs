use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRSiteSummary holds the count of replicated items in site replication
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRSiteSummary {
    #[serde(rename = "ReplicatedBuckets")]
    pub replicated_buckets: i64, // count of buckets replicated across sites
    #[serde(rename = "ReplicatedTags")]
    pub replicated_tags: i64, // count of buckets with tags replicated across sites
    #[serde(rename = "ReplicatedBucketPolicies")]
    pub replicated_bucket_policies: i64, // count of policies replicated across sites
    #[serde(rename = "ReplicatedIAMPolicies")]
    pub replicated_iam_policies: i64, // count of IAM policies replicated across sites
    #[serde(rename = "ReplicatedUsers")]
    pub replicated_users: i64, // count of users replicated across sites
    #[serde(rename = "ReplicatedGroups")]
    pub replicated_groups: i64, // count of groups replicated across sites
    #[serde(rename = "ReplicatedLockConfig")]
    pub replicated_lock_config: i64, // count of object lock config replicated across sites
    #[serde(rename = "ReplicatedSSEConfig")]
    pub replicated_sse_config: i64, // count of SSE config replicated across sites
    #[serde(rename = "ReplicatedVersioningConfig")]
    pub replicated_versioning_config: i64, // count of versioning config replicated across sites
    #[serde(rename = "ReplicatedQuotaConfig")]
    pub replicated_quota_config: i64, // count of quota config replicated across sites
    #[serde(rename = "ReplicatedUserPolicyMappings")]
    pub replicated_user_policy_mappings: i64, // count of user policy mappings replicated across sites
    #[serde(rename = "ReplicatedGroupPolicyMappings")]
    pub replicated_group_policy_mappings: i64, // count of group policy mappings replicated across sites
    #[serde(rename = "ReplicatedILMExpiryRules")]
    pub replicated_ilm_expiry_rules: i64, // count of ILM expiry rules replicated across sites
    #[serde(rename = "ReplicatedCorsConfig")]
    pub replicated_cors_config: i64, // count of CORS config replicated across sites

    #[serde(rename = "TotalBucketsCount")]
    pub total_buckets_count: i64, // total buckets on this site
    #[serde(rename = "TotalTagsCount")]
    pub total_tags_count: i64, // total count of buckets with tags on this site
    #[serde(rename = "TotalBucketPoliciesCount")]
    pub total_bucket_policies_count: i64, // total count of buckets with bucket policy for this site
    #[serde(rename = "TotalIAMPoliciesCount")]
    pub total_iam_policies_count: i64, // total count of IAM policies for this site
    #[serde(rename = "TotalLockConfigCount")]
    pub total_lock_config_count: i64, // total count of buckets with object lock config for this site
    #[serde(rename = "TotalSSEConfigCount")]
    pub total_sse_config_count: i64, // total count of buckets with SSE config
    #[serde(rename = "TotalVersioningConfigCount")]
    pub total_versioning_config_count: i64, // total count of buckets with versioning config
    #[serde(rename = "TotalQuotaConfigCount")]
    pub total_quota_config_count: i64, // total count of buckets with quota config
    #[serde(rename = "TotalUsersCount")]
    pub total_users_count: i64, // total number of users seen on this site
    #[serde(rename = "TotalGroupsCount")]
    pub total_groups_count: i64, // total number of groups seen on this site
    #[serde(rename = "TotalUserPolicyMappingCount")]
    pub total_user_policy_mapping_count: i64, // total number of user policy mappings seen on this site
    #[serde(rename = "TotalGroupPolicyMappingCount")]
    pub total_group_policy_mapping_count: i64, // total number of group policy mappings seen on this site
    #[serde(rename = "TotalILMExpiryRulesCount")]
    pub total_ilm_expiry_rules_count: i64, // total number of ILM expiry rules seen on this site
    #[serde(rename = "TotalCorsConfigCount")]
    pub total_cors_config_count: i64, // total number of CORS config seen on the site
    #[serde(rename = "APIVersion")]
    pub api_version: String,
}

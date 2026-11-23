use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::peer_info::PeerInfo;
use crate::site_replication::sr_bucket_stats_summary::SRBucketStatsSummary;
use crate::site_replication::sr_policy_stats_summary::SRPolicyStatsSummary;
use crate::site_replication::sr_user_stats_summary::SRUserStatsSummary;
use crate::site_replication::sr_group_stats_summary::SRGroupStatsSummary;
use crate::site_replication::srilm_expiry_stats_summary::SRILMExpiryStatsSummary;
use crate::site_replication::sr_site_summary::SRSiteSummary;
use crate::site_replication::sr_metrics_summary::SRMetricsSummary;

/// SRStatusInfo returns detailed status on site replication status
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SRStatusInfo {
    #[serde(rename = "Enabled")]
    pub enabled: bool,
    #[serde(rename = "MaxBuckets")]
    pub max_buckets: usize, // maximum buckets seen across sites
    #[serde(rename = "MaxUsers")]
    pub max_users: usize, // maximum users seen across sites
    #[serde(rename = "MaxGroups")]
    pub max_groups: usize, // maximum groups seen across sites
    #[serde(rename = "MaxPolicies")]
    pub max_policies: usize, // maximum policies across sites
    #[serde(rename = "MaxILMExpiryRules")]
    pub max_ilm_expiry_rules: usize, // maximum ILM expiry rules across sites
    #[serde(rename = "Sites")]
    pub sites: GoMap<String, PeerInfo>, // deployment->sitename
    #[serde(rename = "StatsSummary")]
    pub stats_summary: GoMap<String, SRSiteSummary>, // map of deployment id -> site stat
    // BucketStats map of bucket to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "BucketStats")]
    pub bucket_stats: GoMap<String, HashMap<String, SRBucketStatsSummary>>,
    // PolicyStats map of policy to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "PolicyStats")]
    pub policy_stats: GoMap<String, HashMap<String, SRPolicyStatsSummary>>,
    // UserStats map of user to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "UserStats")]
    pub user_stats: GoMap<String, HashMap<String, SRUserStatsSummary>>,
    // GroupStats map of group to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "GroupStats")]
    pub group_stats: GoMap<String, HashMap<String, SRGroupStatsSummary>>,
    // Metrics summary of SRMetrics
    #[serde(rename = "Metrics")]
    pub metrics: SRMetricsSummary,
    // ILMExpiryStats map of ILM Expiry rules to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific ILM expiry rule's stats are requested
    #[serde(rename = "ILMExpiryStats")]
    pub ilm_expiry_stats: GoMap<String, HashMap<String, SRILMExpiryStatsSummary>>,
    #[serde(rename = "apiVersion", skip_serializing_if = "String::is_empty")]
    pub api_version: String,
}

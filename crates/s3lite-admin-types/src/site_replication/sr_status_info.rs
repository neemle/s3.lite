use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::nullable_map::WireMap;
use crate::site_replication::PeerInfo;
use crate::site_replication::SRBucketStatsSummary;
use crate::site_replication::SRPolicyStatsSummary;
use crate::site_replication::SRUserStatsSummary;
use crate::site_replication::SRGroupStatsSummary;
use crate::site_replication::SRILMExpiryStatsSummary;
use crate::site_replication::SRSiteSummary;
use crate::site_replication::SRMetricsSummary;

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
    pub sites: WireMap<String, PeerInfo>, // deployment->sitename
    #[serde(rename = "StatsSummary")]
    pub stats_summary: WireMap<String, SRSiteSummary>, // map of deployment id -> site stat
    // BucketStats map of bucket to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "BucketStats")]
    pub bucket_stats: WireMap<String, HashMap<String, SRBucketStatsSummary>>,
    // PolicyStats map of policy to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "PolicyStats")]
    pub policy_stats: WireMap<String, HashMap<String, SRPolicyStatsSummary>>,
    // UserStats map of user to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "UserStats")]
    pub user_stats: WireMap<String, HashMap<String, SRUserStatsSummary>>,
    // GroupStats map of group to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    #[serde(rename = "GroupStats")]
    pub group_stats: WireMap<String, HashMap<String, SRGroupStatsSummary>>,
    // Metrics summary of SRMetrics
    #[serde(rename = "Metrics")]
    pub metrics: SRMetricsSummary,
    // ILMExpiryStats map of ILM Expiry rules to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific ILM expiry rule's stats are requested
    #[serde(rename = "ILMExpiryStats")]
    pub ilm_expiry_stats: WireMap<String, HashMap<String, SRILMExpiryStatsSummary>>,
    #[serde(rename = "apiVersion", skip_serializing_if = "String::is_empty")]
    pub api_version: String,
}

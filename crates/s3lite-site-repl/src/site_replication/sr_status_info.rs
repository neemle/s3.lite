use std::collections::HashMap;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::site_replication::sr_bucket_stats_summary::SrBucketStatsSummary;
use crate::site_replication::sr_policy_stats_summary::SrPolicyStatsSummary;
use crate::site_replication::sr_user_stats_summary::SrUserStatsSummary;
use crate::site_replication::sr_group_stats_summary::SrGroupStatsSummary;
use crate::site_replication::sr_ilm_expiry_rule_stats_summary::SrILMExpiryRuleStatsSummary;

#[derive(Clone, Debug, Default)]
pub struct SrStatusInfo {
    // SRStatusInfo returns detailed status on site replication status
    pub enabled: bool,
    pub max_buckets: usize,        // maximum buckets seen across sites
    pub max_users: usize,          // maximum users seen across sites
    pub max_groups: usize,         // maximum groups seen across sites
    pub max_policies: usize,       // maximum policies across sites
    pub max_ilm_expiry_rules: usize, // maximum ILM expiry rules across sites
    pub sites: HashMap<String, admin_types::PeerInfo>, // deployment->sitename
    pub stats_summary: HashMap<String, admin_types::SRSiteSummary>, // map of deployment id -> site stat
    // BucketStats map of bucket to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    pub bucket_stats: HashMap<String, HashMap<String, SrBucketStatsSummary>>,
    // PolicyStats map of policy to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    pub policy_stats: HashMap<String, HashMap<String, SrPolicyStatsSummary>>,
    // UserStats map of user to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    pub user_stats: HashMap<String, HashMap<String, SrUserStatsSummary>>,
    // GroupStats map of group to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific bucket's stats are requested
    pub group_stats: HashMap<String, HashMap<String, SrGroupStatsSummary>>,
    // ILMExpiryRulesStats map of ILM expiry rules to slice of deployment IDs with stats. This is populated only if there are
    // mismatches or if a specific ILM expiry rule's stats are requested
    pub ilm_expiry_rules_stats: HashMap<String, HashMap<String, SrILMExpiryRuleStatsSummary>>,
    // PeerStates map of site replication sites to their site replication states
    pub peer_states: HashMap<String, admin_types::SRStateInfo>,
    pub metrics: admin_types::SRMetricsSummary,
    pub updated_at: Timestamp,
}

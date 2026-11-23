use crate::metrics::opt_merge::nil_if_empty;
use crate::metrics::null_default;
use crate::metrics::sorted;
use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;
use crate::metrics::opt_merge::{merge_timed_map, merge_u64_map};
use crate::metrics::scanner_metrics_last_minute::ScannerMetricsLastMinute;

// ScannerMetrics contains scanner information.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScannerMetrics {
    // Time these metrics were collected
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,

    // Current scanner cycle
    #[serde(rename = "current_cycle", default)]
    pub current_cycle: u64,

    // Start time of current cycle
    #[serde(rename = "current_started", default)]
    pub current_started: Timestamp,

    // History of when last cycles completed
    #[serde(rename = "cycle_complete_times", default)]
    #[serde(deserialize_with = "null_default", serialize_with = "nil_if_empty")]
    pub cycles_completed_at: Vec<Timestamp>,

    // Number of accumulated operations by type since server restart.
    #[serde(rename = "ongoing_buckets", default)]
    pub ongoing_buckets: i32,

    // Stats per bucket, a map between bucket name and scan stats in all erasure sets (BucketScanInfo has no json tags).
    #[serde(rename = "per_bucket_stats", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub per_bucket_stats: HashMap<String, Vec<serde_json::Value>>,

    // Number of accumulated operations by type since server restart.
    #[serde(rename = "life_time_ops", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub life_time_ops: HashMap<String, u64>,

    // Number of accumulated ILM operations by type since server restart.
    #[serde(rename = "ilm_ops", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub life_time_ilm: HashMap<String, u64>,

    // Last minute operation statistics.
    #[serde(rename = "last_minute", default)]
    pub last_minute: ScannerMetricsLastMinute,

    // Currently active path(s) being scanned.
    #[serde(rename = "active", default, skip_serializing_if = "Vec::is_empty")]
    pub active_paths: Vec<String>,
}

impl ScannerMetrics {
// Merge other into 's'.
    pub fn merge(&mut self, other: &ScannerMetrics) {
        if self.collected_at < other.collected_at {
            self.collected_at = other.collected_at;
        }
        if self.ongoing_buckets < other.ongoing_buckets {
            self.ongoing_buckets = other.ongoing_buckets;
        }
        if self.current_cycle < other.current_cycle {
            self.current_cycle = other.current_cycle;
            self.cycles_completed_at = other.cycles_completed_at.clone();
            self.current_started = other.current_started;
        }
        if other.current_cycle == self.current_cycle && self.cycles_completed_at.len() < other.cycles_completed_at.len() {
            self.cycles_completed_at = other.cycles_completed_at.clone();
        }
        merge_u64_map(&mut self.life_time_ops, &other.life_time_ops);
        merge_u64_map(&mut self.life_time_ilm, &other.life_time_ilm);
        merge_timed_map(&mut self.last_minute.actions, &other.last_minute.actions);
        merge_timed_map(&mut self.last_minute.ilm, &other.last_minute.ilm);
        self.active_paths.extend(other.active_paths.iter().cloned());
        self.active_paths.sort();
    }
}

use crate::metrics::opt_merge::is_zero_i32;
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
use crate::metrics::disk_io_stats::DiskIOStats;
use crate::metrics::disk_metric_last_minute::DiskMetricLastMinute;

// DiskMetric contains metrics for one or more disks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskMetric {
    // Time these metrics were collected
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,

    // Number of disks
    #[serde(rename = "n_disks", default)]
    pub n_disks: i32,

    // Offline disks
    #[serde(rename = "offline", default, skip_serializing_if = "is_zero_i32")]
    pub offline: i32,

    // Healing disks
    #[serde(rename = "healing", default, skip_serializing_if = "is_zero_i32")]
    pub healing: i32,

    // Number of accumulated operations by type since server restart.
    #[serde(rename = "life_time_ops", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub life_time_ops: HashMap<String, u64>,

    // Last minute statistics.
    #[serde(rename = "last_minute", default)]
    pub last_minute: DiskMetricLastMinute,

    // IOStats contains IO stats of all disks
    #[serde(rename = "iostats", default)]
    pub io_stats: DiskIOStats,
}

impl DiskMetric {
// Merge other into 's'.
    pub fn merge(&mut self, other: &DiskMetric) {
        if self.collected_at < other.collected_at {
            self.collected_at = other.collected_at;
        }
        self.n_disks += other.n_disks;
        self.offline += other.offline;
        self.healing += other.healing;
        merge_u64_map(&mut self.life_time_ops, &other.life_time_ops);
        merge_timed_map(&mut self.last_minute.operations, &other.last_minute.operations);
        self.io_stats.add(&other.io_stats);
    }
}

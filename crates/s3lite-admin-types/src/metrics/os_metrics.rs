use crate::metrics::opt_merge::opt_map_is_empty;
use crate::metrics::sorted_opt;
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
use crate::metrics::os_metrics_last_minute::OSMetricsLastMinute;

// OSMetrics contains metrics for OS operations.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OSMetrics {
    // Time these metrics were collected
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,

    // Number of accumulated operations by type since server restart.
    #[serde(rename = "life_time_ops", default, skip_serializing_if = "opt_map_is_empty", serialize_with = "sorted_opt")]
    pub life_time_ops: Option<HashMap<String, u64>>,

    // Last minute statistics.
    #[serde(rename = "last_minute", default)]
    pub last_minute: OSMetricsLastMinute,
}

impl OSMetrics {
// Merge other into 'o'.
    pub fn merge(&mut self, other: &OSMetrics) {
        if self.collected_at < other.collected_at {
            self.collected_at = other.collected_at;
        }
        if let Some(operations) = &other.life_time_ops {
            merge_u64_map(self.life_time_ops.get_or_insert_with(HashMap::new), operations);
        }
        if let Some(operations) = &other.last_minute.operations {
            merge_timed_map(self.last_minute.operations.get_or_insert_with(HashMap::new), operations);
        }
    }
}

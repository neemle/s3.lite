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
use crate::metrics::metrics::Metrics;
use crate::metrics::disk_metric::DiskMetric;

// RealtimeMetrics provides realtime metrics.
// This is intended to be expanded over time to cover more types.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RealtimeMetrics {
    // Error indicates an error occurred.
    #[serde(rename = "errors", default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    // Hosts indicates the hosts that were included in the metrics.
    #[serde(rename = "hosts", default)]
    pub hosts: Vec<String>,
    // Aggregated contains aggregated metrics for all hosts.
    #[serde(rename = "aggregated", default)]
    pub aggregated: Metrics,
    // ByHost contains metrics for each host if requested.
    #[serde(rename = "by_host", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub by_host: HashMap<String, Metrics>,
    // ByDisk contains metrics for each disk if requested.
    #[serde(rename = "by_disk", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub by_disk: HashMap<String, DiskMetric>,
    // Final indicates whether this is the final packet and the receiver can exit.
    #[serde(rename = "final", default)]
    pub final_: bool,
}

impl RealtimeMetrics {
// Merge will merge other into r.
    pub fn merge(&mut self, other: &RealtimeMetrics) {
        self.errors.extend(other.errors.iter().cloned());
        self.hosts.extend(other.hosts.iter().cloned());
        self.aggregated.merge(&other.aggregated);
        for (k, value) in &other.by_host {
            self.by_host.insert(k.clone(), value.clone());
        }
        for (k, value) in &other.by_disk {
            match self.by_disk.get_mut(k) {
                Some(existing) => existing.merge(value),
                None => {
                    self.by_disk.insert(k.clone(), value.clone());
                }
            }
        }
        if other.final_ {
            self.final_ = true;
        }
    }
}

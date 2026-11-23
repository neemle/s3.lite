use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// NetMetrics contains metrics for a network interface.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetMetrics {
    // Time these metrics were collected
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,

    // net of Interface
    #[serde(rename = "interfaceName", default)]
    pub interface_name: String,

    #[serde(rename = "netstats", default)]
    pub net_stats: NetDevLine,
}

impl NetMetrics {
// Merge other into 'n'.
    pub fn merge(&mut self, other: &NetMetrics) {
        if self.collected_at < other.collected_at {
            self.collected_at = other.collected_at;
        }
        // Go's Merge only sums the counters: the merged (aggregated) entry has no interface name.
        self.net_stats.add(&other.net_stats);
    }
}

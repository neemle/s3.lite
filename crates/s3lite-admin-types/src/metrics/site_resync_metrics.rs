use crate::metrics::null_default;
use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// SiteResyncMetrics contains metrics for site resync operation
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SiteResyncMetrics {
    #[serde(rename = "collected", default)]
    pub collected_at: Timestamp,
    // Status of resync operation
    #[serde(rename = "resyncStatus", default, skip_serializing_if = "String::is_empty")]
    pub resync_status: String,
    #[serde(rename = "startTime", default)]
    pub start_time: Timestamp,
    #[serde(rename = "lastUpdate", default)]
    pub last_update: Timestamp,
    #[serde(rename = "numBuckets", default)]
    pub num_buckets: i64,
    #[serde(rename = "resyncID", default)]
    pub resync_id: String,
    #[serde(rename = "deplID", default)]
    pub depl_id: String,

    // Completed size in bytes
    #[serde(rename = "completedReplicationSize", default)]
    pub replicated_size: i64,
    // Total number of objects replicated
    #[serde(rename = "replicationCount", default)]
    pub replicated_count: i64,
    // Failed size in bytes
    #[serde(rename = "failedReplicationSize", default)]
    pub failed_size: i64,
    // Total number of failed operations
    #[serde(rename = "failedReplicationCount", default)]
    pub failed_count: i64,
    // Buckets that could not be synced
    #[serde(rename = "failedBuckets", default, deserialize_with = "null_default")]
    pub failed_buckets: Vec<String>,
    // Last bucket/object replicated.
    #[serde(rename = "bucket", default, skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "object", default, skip_serializing_if = "String::is_empty")]
    pub object: String,
}

impl SiteResyncMetrics {
// Merge other into 'o'.
    pub fn merge(&mut self, other: &SiteResyncMetrics) {
        if self.collected_at < other.collected_at {
            *self = other.clone();
        }
    }
}

use s3lite_time::Timestamp;
use crate::domain::types::last_minute::{LastMinuteHistogram, size_tag_to_string};
use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, MIN_LARGE_OBJ_SIZE, RTimedMetrics, ReplicationLastHour,
    ReplicationLastMinute, ReplicationMRFStats, XferStats,
};
use s3lite_admin_types::ProxyMetric;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use crate::admin_types;
use crate::cmd::bucket_stats::replication_latency::ReplicationLatency;

impl BucketReplicationStat {
// copyStat - a deep copy of the target stat (the ErrCounts map of `Failed` is copied by its clone).
    pub(super) fn copy_stat(&self) -> BucketReplicationStat {
        BucketReplicationStat {
            replicated_size: self.replicated_size,
            replica_size: self.replica_size,
            latency: self.latency.clone(),
            band_width_limit_in_bytes_per_second: self.band_width_limit_in_bytes_per_second,
            current_bandwidth_in_bytes_per_second: self.current_bandwidth_in_bytes_per_second,
            xfer_rate_lrg: Box::new(self.xfer_rate_lrg.duplicate()),
            xfer_rate_sml: Box::new(self.xfer_rate_sml.duplicate()),
            replicated_count: self.replicated_count,
            failed: self.failed.clone(),
            fail_stats: self.fail_stats.clone(),
            ..Default::default()
        }
    }
}

/// BucketReplicationStat represents inline replication statistics
/// such as pending, failed and completed bytes in total for a bucket
/// remote target
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BucketReplicationStat {
    // Pending size in bytes
    //	PendingSize int64 `json:"pendingReplicationSize"`
    // Completed size in bytes
    #[serde(rename = "completedReplicationSize")]
    pub replicated_size: i64,
    // Total Replica size in bytes
    #[serde(rename = "replicaSize")]
    pub replica_size: i64,
    // Collect stats for failures
    #[serde(skip)]
    pub fail_stats: RTimedMetrics,

    // Total number of failed operations including metadata updates in the last minute
    #[serde(rename = "failed")]
    pub failed: admin_types::TimedErrStats,
    // Total number of completed operations
    #[serde(rename = "replicationCount")]
    pub replicated_count: i64,
    // Replication latency information
    #[serde(rename = "replicationLatency")]
    pub latency: ReplicationLatency,
    // bandwidth limit for target
    #[serde(rename = "limitInBits")]
    pub band_width_limit_in_bytes_per_second: i64,
    // current bandwidth reported
    #[serde(rename = "currentBandwidth")]
    pub current_bandwidth_in_bytes_per_second: f64,
    // transfer rate for large uploads
    #[serde(skip)] // msg:"lt"
    pub xfer_rate_lrg: Box<XferStats>,
    // transfer rate for small uploads
    #[serde(skip)] // msg:"st"
    pub xfer_rate_sml: Box<XferStats>,

    // Deprecated fields
    // Pending size in bytes
    #[serde(rename = "pendingReplicationSize")]
    pub pending_size: i64,
    // Failed size in bytes
    #[serde(rename = "failedReplicationSize")]
    pub failed_size: i64,
    // Total number of pending operations including metadata updates
    #[serde(rename = "pendingReplicationCount")]
    pub pending_count: i64,
    // Total number of failed operations including metadata updates
    #[serde(rename = "failedReplicationCount")]
    pub failed_count: i64,
}

impl BucketReplicationStat {
pub fn has_replication_usage(&self) -> bool {
        self.fail_stats.since_uptime.count > 0
            || self.replicated_size > 0
            || self.replica_size > 0
    }

pub fn update_xfer_rate(&mut self, size: i64, duration: Duration) {
        if size > MIN_LARGE_OBJ_SIZE {
            self.xfer_rate_lrg.add_size(size, duration);
        } else {
            self.xfer_rate_sml.add_size(size, duration);
        }
    }
}

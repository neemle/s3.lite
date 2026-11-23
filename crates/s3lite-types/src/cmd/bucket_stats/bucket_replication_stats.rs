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
use crate::cmd::bucket_stats::bucket_replication_stat::BucketReplicationStat;

/// BucketReplicationStats represents inline replication statistics
/// such as pending, failed and completed bytes in total for a bucket
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BucketReplicationStats {
    #[serde(rename = "Stats", default, skip_serializing_if = "HashMap::is_empty")]
    pub stats: HashMap<String, BucketReplicationStat>,
    // Completed size in bytes
    #[serde(rename = "completedReplicationSize")]
    pub replicated_size: i64,
    // Total Replica size in bytes
    #[serde(rename = "replicaSize")]
    pub replica_size: i64,
    // Total failed operations including metadata updates for various time frames
    #[serde(rename = "failed")]
    pub failed: admin_types::TimedErrStats,

    // Total number of completed operations
    #[serde(rename = "replicationCount")]
    pub replicated_count: i64,
    // Total number of replica received
    #[serde(rename = "replicaCount")]
    pub replica_count: i64,

    // in Queue stats for bucket - from qCache
    #[serde(rename = "queued")]
    pub q_stat: InQueueMetric,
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

impl BucketReplicationStats {
/// Clone creates a new BucketReplicationStats copy
    pub fn duplicate(&self) -> BucketReplicationStats {
        // This is called only by replicationStats cache and already holds a
        // read lock before calling Clone()

        let mut stats = BucketReplicationStats {
            stats: HashMap::new(),
            replicated_size: self.replicated_size,
            replica_size: self.replica_size,
            failed: self.failed.clone(),
            replicated_count: self.replicated_count,
            replica_count: self.replica_count,
            q_stat: self.q_stat.clone(),
            pending_size: self.pending_size,
            failed_size: self.failed_size,
            pending_count: self.pending_count,
            failed_count: self.failed_count,
        };
        // We need to copy the map, so we do not reference the one in `brs`.
        stats.stats = self.stats.iter().map(|(arn, state)| (arn.clone(), state.copy_stat())).collect();
        stats
    }
}

impl BucketReplicationStats {
pub fn has_replication_usage(&self) -> bool {
        let bucket_replication_stats = self;
        for (_, stat) in bucket_replication_stats.stats.iter() {
            if stat.has_replication_usage() {
                return true;
            }
        }
        false
    }
}

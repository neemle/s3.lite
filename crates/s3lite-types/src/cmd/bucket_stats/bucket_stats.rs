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
use crate::cmd::bucket_stats::bucket_replication_stats::BucketReplicationStats;
use crate::cmd::bucket_stats::replication_queue_stats::ReplicationQueueStats;

/// BucketStats bucket statistics
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BucketStats {
    #[serde(rename = "uptime")]
    pub uptime: i64,
    #[serde(rename = "currStats")]
    pub replication_stats: BucketReplicationStats, // current replication stats since cluster startup
    #[serde(rename = "queueStats")]
    pub queue_stats: ReplicationQueueStats, // replication queue stats
    #[serde(rename = "proxyStats")]
    pub proxy_stats: ProxyMetric,
}

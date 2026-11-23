use s3lite_admin_types::ProxyMetric;
use serde::{Deserialize, Serialize};
use crate::cmd::bucket_stats::BucketReplicationStats;
use crate::cmd::bucket_stats::ReplicationQueueStats;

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

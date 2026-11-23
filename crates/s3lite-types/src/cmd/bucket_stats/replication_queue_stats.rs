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
use crate::cmd::bucket_stats::repl_q_node_stats::ReplQNodeStats;

/// ReplicationQueueStats holds overall queue stats for replication
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReplicationQueueStats {
    #[serde(rename = "nodes")]
    pub nodes: Vec<ReplQNodeStats>,
    #[serde(rename = "uptime")]
    pub uptime: i64,
}

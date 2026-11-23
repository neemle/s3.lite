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
use crate::cmd::bucket_stats::r_metric_name::RMetricName;

/// ReplQNodeStats holds queue stats for replication per node
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReplQNodeStats {
    #[serde(rename = "nodeName")]
    pub node_name: String,
    #[serde(rename = "uptime")]
    pub uptime: i64,
    #[serde(rename = "activeWorkers")]
    pub active_workers: ActiveWorkerStat,
    #[serde(rename = "transferSummary")]
    pub xfer_stats: HashMap<RMetricName, XferStats>,
    #[serde(rename = "tgtTransferStats")]
    pub tgt_xfer_stats: HashMap<String, HashMap<RMetricName, XferStats>>,
    #[serde(rename = "queueStats")]
    pub q_stats: InQueueMetric,
    #[serde(rename = "mrfStats")]
    pub mrf_stats: ReplicationMRFStats,
}

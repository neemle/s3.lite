use crate::reloc::replication::{
    ActiveWorkerStat, InQueueMetric, ReplicationMRFStats, XferStats,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::cmd::bucket_stats::RMetricName;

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

use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;
use s3lite_time::Timestamp;

// SRMetric captures replication metrics for a deployment
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetric {
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "totalDowntime")]
    pub total_downtime: Duration,
    #[serde(rename = "lastOnline")]
    pub last_online: Timestamp,
    #[serde(rename = "isOnline")]
    pub online: bool,
    #[serde(rename = "latency")]
    pub latency: admin_types::LatencyStat,

    // replication metrics across buckets roll up
    #[serde(rename = "replicatedSize")]
    pub replicated_size: i64,
    // Total number of completed operations
    #[serde(rename = "replicatedCount")]
    pub replicated_count: i64,
    // Failed captures replication errors in various time windows

    #[serde(rename = "failed")]
    pub failed: admin_types::TimedErrStats,

    #[serde(rename = "transferSummary")]
    pub xfer_stats: HashMap<RMetricName, XferStats>,
}

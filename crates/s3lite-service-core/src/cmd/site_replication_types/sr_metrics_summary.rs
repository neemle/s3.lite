use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::site_replication_types::sr_metric::SRMetric;

// SRMetricsSummary captures summary of replication counts across buckets on site
// along with op metrics rollup.
#[derive(Default, Serialize, Deserialize)]
pub struct SRMetricsSummary {
    // op metrics roll up
    #[serde(rename = "activeWorkers")]
    pub active_workers: ActiveWorkerStat,

    // Total Replica size in bytes
    #[serde(rename = "replicaSize")]
    pub replica_size: i64,

    // Total number of replica received
    #[serde(rename = "replicaCount")]
    pub replica_count: i64,
    // Queued operations
    #[serde(rename = "queued")]
    pub queued: InQueueMetric,
    // Proxy stats
    #[serde(rename = "proxied")]
    pub proxied: ProxyMetric,
    // replication metrics summary for each site replication peer
    #[serde(rename = "replMetrics")]
    pub metrics: HashMap<String, SRMetric>,
    // uptime of node being queried for site replication metrics
    #[serde(rename = "uptime")]
    pub uptime: i64,
}

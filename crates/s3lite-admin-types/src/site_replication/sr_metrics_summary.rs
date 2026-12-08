use serde::{Deserialize, Serialize};
use crate::nullable_map::WireMap;
use crate::site_replication::WorkerStat;
use crate::site_replication::InQueueMetric;
use crate::site_replication::ReplProxyMetric;
use crate::site_replication::SRMetric;
use crate::site_replication::Counter;

/// SRMetricsSummary captures summary of replication counts across buckets on site
/// along with op metrics rollup.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SRMetricsSummary {
    // op metrics roll up
    #[serde(rename = "activeWorkers")]
    pub active_workers: WorkerStat,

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
    pub proxied: ReplProxyMetric,
    // replication metrics summary for each site replication peer
    #[serde(rename = "replMetrics")]
    pub metrics: WireMap<String, SRMetric>,
    // uptime of node being queried for site replication metrics
    #[serde(rename = "uptime")]
    pub uptime: i64,
    // represents the retry count
    #[serde(rename = "retries")]
    pub retries: Counter,
    // represents the error count
    #[serde(rename = "errors")]
    pub errors: Counter,
}

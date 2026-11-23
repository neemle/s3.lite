use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::worker_stat::WorkerStat;
use crate::site_replication::in_queue_metric::InQueueMetric;
use crate::site_replication::repl_proxy_metric::ReplProxyMetric;
use crate::site_replication::sr_metric::SRMetric;
use crate::site_replication::counter::Counter;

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
    pub metrics: GoMap<String, SRMetric>,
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

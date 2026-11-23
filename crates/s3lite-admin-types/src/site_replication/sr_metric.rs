use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::timed_err_stats::TimedErrStats;
use crate::site_replication::latency_stat::LatencyStat;
use crate::site_replication::xfer_stats::XferStats;
use crate::site_replication::repl_mrf_stats::ReplMRFStats;
use crate::site_replication::downtime_info::DowntimeInfo;

/// SRMetric captures replication metrics for a deployment
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SRMetric {
    #[serde(rename = "deploymentID")]
    pub deployment_id: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "totalDowntime", with = "crate::bucket_targets::admin_duration_ns")]
    pub total_downtime: Duration,
    #[serde(rename = "lastOnline")]
    pub last_online: Timestamp,
    #[serde(rename = "isOnline")]
    pub online: bool,
    #[serde(rename = "latency")]
    pub latency: LatencyStat,

    // replication metrics across buckets roll up
    #[serde(rename = "replicatedSize")]
    pub replicated_size: i64,
    // Total number of completed operations
    #[serde(rename = "replicatedCount")]
    pub replicated_count: i64,
    // Failed captures replication errors in various time windows
    #[serde(rename = "failed")]
    pub failed: TimedErrStats,

    #[serde(rename = "transferSummary")]
    pub xfer_stats: GoMap<crate::s3_client::pkg::replication::MetricName, XferStats>,
    // MRFStats captures current backlog entries in the last 5 minutes
    #[serde(rename = "mrfStats")]
    pub mrf_stats: ReplMRFStats,
    // DowntimeInfo captures the link information
    #[serde(rename = "downtimeInfo")]
    pub downtime_info: DowntimeInfo,
}

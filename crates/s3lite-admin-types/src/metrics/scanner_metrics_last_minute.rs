use crate::metrics::sorted;
use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// ScannerMetricsLastMinute holds last minute scanner stats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScannerMetricsLastMinute {
    #[serde(rename = "actions", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub actions: HashMap<String, TimedAction>,
    #[serde(rename = "ilm", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub ilm: HashMap<String, TimedAction>,
}

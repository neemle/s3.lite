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

// DiskMetricLastMinute holds last minute disk operation stats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskMetricLastMinute {
    #[serde(rename = "operations", default, skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted")]
    pub operations: HashMap<String, TimedAction>,
}

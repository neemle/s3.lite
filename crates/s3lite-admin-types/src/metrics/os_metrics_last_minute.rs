use crate::metrics::opt_merge::opt_map_is_empty;
use crate::metrics::sorted_opt;
use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// OSMetricsLastMinute holds last minute OS operation stats.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OSMetricsLastMinute {
    #[serde(rename = "operations", default, skip_serializing_if = "opt_map_is_empty", serialize_with = "sorted_opt")]
    pub operations: Option<HashMap<String, TimedAction>>,
}

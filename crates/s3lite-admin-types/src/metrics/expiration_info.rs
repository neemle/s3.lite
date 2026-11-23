use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// ExpirationInfo - batch expiration progress info
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExpirationInfo {
    // Last bucket/object key rotated
    #[serde(rename = "lastBucket", default)]
    pub bucket: String,
    #[serde(rename = "lastObject", default)]
    pub object: String,

    // Verbose information
    #[serde(rename = "objects", default)]
    pub objects: i64,
    #[serde(rename = "objectsFailed", default)]
    pub objects_failed: i64,
    #[serde(rename = "deleteMarkers", default)]
    pub delete_markers: i64,
    #[serde(rename = "deleteMarkersFailed", default)]
    pub delete_markers_failed: i64,
}

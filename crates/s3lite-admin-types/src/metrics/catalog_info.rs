use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;

// CatalogInfo - batch catalog progress info
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CatalogInfo {
    #[serde(rename = "lastBucketScanned", default)]
    pub last_bucket_scanned: String,
    #[serde(rename = "lastObjectScanned", default)]
    pub last_object_scanned: String,
    #[serde(rename = "lastBucketMatched", default)]
    pub last_bucket_matched: String,
    #[serde(rename = "lastObjectMatched", default)]
    pub last_object_matched: String,
    #[serde(rename = "objectsScannedCount", default)]
    pub objects_scanned_count: u64,
    #[serde(rename = "objectsMatchedCount", default)]
    pub objects_matched_count: u64,
    #[serde(rename = "recordsWrittenCount", default)]
    pub records_written_count: u64,
    #[serde(rename = "outputObjectsCount", default)]
    pub output_objects_count: u64,
    #[serde(rename = "manifestPathBucket", default)]
    pub manifest_path_bucket: String,
    #[serde(rename = "manifestPathObject", default)]
    pub manifest_path_object: String,
    #[serde(rename = "errorMsg", default)]
    pub error_msg: String,
}

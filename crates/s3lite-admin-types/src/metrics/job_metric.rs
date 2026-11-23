use crate::metrics::cpu_stats::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::{MemInfo, TimedAction};
use crate::metrics::cpu_stats::{AvgStat, TimesStat};
use crate::site_replication::ReplicateInfo;
use s3lite_kernel::internal::net::NetDevLine;
use std::time::SystemTime;
use crate::metrics::key_rotation_info::KeyRotationInfo;
use crate::metrics::expiration_info::ExpirationInfo;
use crate::metrics::catalog_info::CatalogInfo;

// JobMetric contains metrics for a single batch job
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JobMetric {
    #[serde(rename = "jobID", default)]
    pub job_id: String,
    #[serde(rename = "jobType", default)]
    pub job_type: String,
    #[serde(rename = "startTime", default)]
    pub start_time: Timestamp,
    #[serde(rename = "lastUpdate", default)]
    pub last_update: Timestamp,
    #[serde(rename = "retryAttempts", default)]
    pub retry_attempts: i32,

    #[serde(rename = "complete", default)]
    pub complete: bool,
    #[serde(rename = "failed", default)]
    pub failed: bool,

    // Specific job type data:
    #[serde(rename = "replicate", default, skip_serializing_if = "Option::is_none")]
    pub replicate: Option<ReplicateInfo>,
    #[serde(rename = "rotation", default, skip_serializing_if = "Option::is_none")]
    pub key_rotate: Option<KeyRotationInfo>,
    #[serde(rename = "expired", default, skip_serializing_if = "Option::is_none")]
    pub expired: Option<ExpirationInfo>,
    #[serde(rename = "catalog", default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<CatalogInfo>,
}

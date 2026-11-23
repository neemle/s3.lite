use std::time::Duration as StdDuration;
use crate::logger::{
    LOG_KIND_ALL, LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL,
    LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION,
    LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING,
    LogKind, LogMask,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::misc::TargetIDStatus;
use s3lite_time::Timestamp;
use crate::info::sysroot::sys_path;
use std::io;
use std::path::Path;

// ---------------------------------------------------------------------------
// ClusterRegistrationInfo (subnet / callhome registration payload)
// ---------------------------------------------------------------------------

/// ClusterInfo - Represents the info about the cluster
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClusterInfo {
    #[serde(rename = "minio_version")]
    pub srv_version: String,
    #[serde(rename = "no_of_server_pools")]
    pub no_of_server_pools: i64,
    #[serde(rename = "no_of_servers")]
    pub no_of_servers: usize,
    #[serde(rename = "no_of_drives")]
    pub no_of_drives: i64,
    #[serde(rename = "no_of_buckets")]
    pub no_of_buckets: u64,
    #[serde(rename = "no_of_objects")]
    pub no_of_objects: u64,
    #[serde(rename = "total_drive_space")]
    pub total_drive_space: u64,
    #[serde(rename = "used_drive_space")]
    pub used_drive_space: u64,
}

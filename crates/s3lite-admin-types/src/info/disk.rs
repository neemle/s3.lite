use crate::info::is_false;
use crate::info::is_zero_f64;
use crate::info::is_zero_u64;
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
use crate::info::disk_metrics::DiskMetrics;

/// Disk holds Disk information
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Disk {
    #[serde(rename = "endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "rootDisk", skip_serializing_if = "is_false")]
    pub root_disk: bool,
    #[serde(rename = "path", skip_serializing_if = "String::is_empty")]
    pub drive_path: String,
    #[serde(rename = "healing", skip_serializing_if = "is_false")]
    pub healing: bool,
    #[serde(rename = "scanning", skip_serializing_if = "is_false")]
    pub scanning: bool,
    #[serde(rename = "state", skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(rename = "uuid", skip_serializing_if = "String::is_empty")]
    pub uuid: String,
    #[serde(rename = "major")]
    pub major: u32,
    #[serde(rename = "minor")]
    pub minor: u32,
    #[serde(rename = "model", skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(rename = "totalspace", skip_serializing_if = "is_zero_u64")]
    pub total_space: u64,
    #[serde(rename = "usedspace", skip_serializing_if = "is_zero_u64")]
    pub used_space: u64,
    #[serde(rename = "availspace", skip_serializing_if = "is_zero_u64")]
    pub available_space: u64,
    #[serde(rename = "readthroughput", skip_serializing_if = "is_zero_f64")]
    pub read_throughput: f64,
    #[serde(rename = "writethroughput", skip_serializing_if = "is_zero_f64")]
    pub write_through_put: f64,
    #[serde(rename = "readlatency", skip_serializing_if = "is_zero_f64")]
    pub read_latency: f64,
    #[serde(rename = "writelatency", skip_serializing_if = "is_zero_f64")]
    pub write_latency: f64,
    #[serde(rename = "utilization", skip_serializing_if = "is_zero_f64")]
    pub utilization: f64,
    #[serde(rename = "metrics", skip_serializing_if = "Option::is_none")]
    pub metrics: Option<DiskMetrics>,
    #[serde(rename = "heal_info", skip_serializing_if = "Option::is_none")]
    pub heal_info: Option<super::super::heal::HealingDisk>,
    #[serde(rename = "used_inodes")]
    pub used_inodes: u64,
    #[serde(rename = "free_inodes", skip_serializing_if = "is_zero_u64")]
    pub free_inodes: u64,
    #[serde(rename = "local", skip_serializing_if = "is_false")]
    pub local: bool,

    // Indexes, will be -1 until assigned a set.
    #[serde(rename = "pool_index")]
    pub pool_index: i64,
    #[serde(rename = "set_index")]
    pub set_index: i64,
    #[serde(rename = "disk_index")]
    pub disk_index: i64,
}

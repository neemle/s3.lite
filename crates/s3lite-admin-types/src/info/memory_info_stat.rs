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

/// process.MemoryInfoStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryInfoStat {
    #[serde(rename = "rss")]
    pub rss: u64,
    #[serde(rename = "vms")]
    pub vms: u64,
    #[serde(rename = "hwm")]
    pub hwm: u64,
    #[serde(rename = "data")]
    pub data: u64,
    #[serde(rename = "stack")]
    pub stack: u64,
    #[serde(rename = "locked")]
    pub locked: u64,
    #[serde(rename = "swap")]
    pub swap: u64,
}

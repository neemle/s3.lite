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

/// process.MemoryMapsStat
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryMapsStat {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "rss")]
    pub rss: u64,
    #[serde(rename = "size")]
    pub size: u64,
    #[serde(rename = "pss")]
    pub pss: u64,
    #[serde(rename = "sharedClean")]
    pub shared_clean: u64,
    #[serde(rename = "sharedDirty")]
    pub shared_dirty: u64,
    #[serde(rename = "privateClean")]
    pub private_clean: u64,
    #[serde(rename = "privateDirty")]
    pub private_dirty: u64,
    #[serde(rename = "referenced")]
    pub referenced: u64,
    #[serde(rename = "anonymous")]
    pub anonymous: u64,
    #[serde(rename = "swap")]
    pub swap: u64,
}

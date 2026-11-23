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

/// Partition contains disk partition information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Partition {
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(rename = "device", skip_serializing_if = "String::is_empty")]
    pub device: String,
    #[serde(rename = "major")]
    pub major: u32,
    #[serde(rename = "minor")]
    pub minor: u32,
    #[serde(rename = "model", skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(rename = "revision", skip_serializing_if = "String::is_empty")]
    pub revision: String,
    #[serde(rename = "mountpoint", skip_serializing_if = "String::is_empty")]
    pub mountpoint: String,
    #[serde(rename = "fs_type", skip_serializing_if = "String::is_empty")]
    pub fs_type: String,
    #[serde(rename = "mount_options", skip_serializing_if = "String::is_empty")]
    pub mount_options: String,
    #[serde(rename = "mount_fs_type", skip_serializing_if = "String::is_empty")]
    pub mount_fs_type: String,
    #[serde(rename = "space_total", skip_serializing_if = "is_zero_u64")]
    pub space_total: u64,
    #[serde(rename = "space_free", skip_serializing_if = "is_zero_u64")]
    pub space_free: u64,
    #[serde(rename = "inode_total", skip_serializing_if = "is_zero_u64")]
    pub inode_total: u64,
    #[serde(rename = "inode_free", skip_serializing_if = "is_zero_u64")]
    pub inode_free: u64,
}

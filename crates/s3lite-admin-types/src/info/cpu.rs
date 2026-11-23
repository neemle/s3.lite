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

/// CPU contains system's CPU information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CPU {
    #[serde(skip)]
    pub cpu: i32,
    #[serde(rename = "vendor_id")]
    pub vendor_id: String,
    #[serde(rename = "family")]
    pub family: String,
    #[serde(rename = "model")]
    pub model: String,
    #[serde(rename = "stepping")]
    pub stepping: i32,
    #[serde(rename = "physical_id")]
    pub physical_id: String,
    #[serde(skip)]
    pub core_id: String,
    #[serde(rename = "cores")]
    pub cores: i32,
    #[serde(rename = "model_name")]
    pub model_name: String,
    #[serde(rename = "mhz")]
    pub mhz: f64,
    #[serde(rename = "cache_size")]
    pub cache_size: i32,
    #[serde(rename = "flags")]
    pub flags: Vec<String>,
    #[serde(rename = "microcode")]
    pub microcode: String,
}

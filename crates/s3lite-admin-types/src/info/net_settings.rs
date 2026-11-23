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

/// NetSettings - rx/tx settings of an interface
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetSettings {
    // hardware capacity
    #[serde(rename = "rx_max_pending")]
    pub rx_max_pending: u32,
    #[serde(rename = "tx_max_pending")]
    pub tx_max_pending: u32,
    #[serde(rename = "max_combined")]
    pub max_combined: u32,
    // configured limits
    #[serde(rename = "rx_pending")]
    pub rx_pending: u32,
    #[serde(rename = "tx_pending")]
    pub tx_pending: u32,
    #[serde(rename = "combined_count")]
    pub combined_count: u32,
}

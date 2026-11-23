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
use crate::info::node_common::NodeCommon;

/// MemInfo contains system's RAM and swap information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemInfo {
    #[serde(flatten)]
    pub node_common: NodeCommon,
    #[serde(rename = "total", skip_serializing_if = "is_zero_u64")]
    pub total: u64,
    #[serde(rename = "used", skip_serializing_if = "is_zero_u64")]
    pub used: u64,
    #[serde(rename = "free", skip_serializing_if = "is_zero_u64")]
    pub free: u64,
    #[serde(rename = "available", skip_serializing_if = "is_zero_u64")]
    pub available: u64,
    #[serde(rename = "shared", skip_serializing_if = "is_zero_u64")]
    pub shared: u64,
    #[serde(rename = "cache", skip_serializing_if = "is_zero_u64")]
    pub cache: u64,
    #[serde(rename = "buffer", skip_serializing_if = "is_zero_u64")]
    pub buffers: u64,
    #[serde(rename = "swap_space_total", skip_serializing_if = "is_zero_u64")]
    pub swap_space_total: u64,
    #[serde(rename = "swap_space_free", skip_serializing_if = "is_zero_u64")]
    pub swap_space_free: u64,
    // Limit will store cgroup limit if configured and
    // less than Total, otherwise same as Total
    #[serde(rename = "limit", skip_serializing_if = "is_zero_u64")]
    pub limit: u64,
}

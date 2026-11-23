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

/// HostInfoStat describes the host status (gopsutil host.InfoStat).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostInfoStat {
    #[serde(rename = "hostname")]
    pub hostname: String,
    #[serde(rename = "uptime")]
    pub uptime: u64,
    #[serde(rename = "bootTime")]
    pub boot_time: u64,
    #[serde(rename = "procs")]
    pub procs: u64,
    #[serde(rename = "os")]
    pub os: String,
    #[serde(rename = "platform")]
    pub platform: String,
    #[serde(rename = "platformFamily")]
    pub platform_family: String,
    #[serde(rename = "platformVersion")]
    pub platform_version: String,
    #[serde(rename = "kernelVersion")]
    pub kernel_version: String,
    #[serde(rename = "kernelArch")]
    pub kernel_arch: String,
    #[serde(rename = "virtualizationSystem")]
    pub virtualization_system: String,
    #[serde(rename = "virtualizationRole")]
    pub virtualization_role: String,
    #[serde(rename = "hostId")]
    pub host_id: String,
}

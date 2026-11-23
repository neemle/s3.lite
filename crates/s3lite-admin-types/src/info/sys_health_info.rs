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
use crate::info::sys_errors::SysErrors;
use crate::info::sys_services::SysServices;
use crate::info::sys_config::SysConfig;
use crate::info::cp_us::CPUs;
use crate::info::partitions::Partitions;
use crate::info::os_info::OSInfo;
use crate::info::mem_info::MemInfo;
use crate::info::proc_info::ProcInfo;
use crate::info::net_info::NetInfo;
use crate::info::kubernetes_info::KubernetesInfo;

/// SysHealthInfo - Includes hardware and system information of the s3.lite cluster
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SysHealthInfo {
    #[serde(rename = "cpus", skip_serializing_if = "Vec::is_empty")]
    pub cpu_info: Vec<CPUs>,
    #[serde(rename = "partitions", skip_serializing_if = "Vec::is_empty")]
    pub partitions: Vec<Partitions>,
    #[serde(rename = "osinfo", skip_serializing_if = "Vec::is_empty")]
    pub os_info: Vec<OSInfo>,
    #[serde(rename = "meminfo", skip_serializing_if = "Vec::is_empty")]
    pub mem_info: Vec<MemInfo>,
    #[serde(rename = "procinfo", skip_serializing_if = "Vec::is_empty")]
    pub proc_info: Vec<ProcInfo>,
    #[serde(rename = "netinfo", skip_serializing_if = "Vec::is_empty")]
    pub net_info: Vec<NetInfo>,
    #[serde(rename = "errors", skip_serializing_if = "Vec::is_empty")]
    pub sys_errs: Vec<SysErrors>,
    #[serde(rename = "services", skip_serializing_if = "Vec::is_empty")]
    pub sys_services: Vec<SysServices>,
    #[serde(rename = "config", skip_serializing_if = "Vec::is_empty")]
    pub sys_config: Vec<SysConfig>,
    #[serde(rename = "kubernetes")]
    pub kubernetes_info: KubernetesInfo,
}

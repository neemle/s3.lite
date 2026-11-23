use crate::info::is_false;
use crate::info::zero_info::is_zero_f32;
use crate::info::is_zero_f64;
use crate::info::is_zero_i32;
use crate::info::is_zero_i64;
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
use crate::info::proc_times_stat::ProcTimesStat;
use crate::info::io_counters_stat::IOCountersStat;
use crate::info::memory_info_stat::MemoryInfoStat;
use crate::info::memory_maps_stat::MemoryMapsStat;
use crate::info::num_ctx_switches_stat::NumCtxSwitchesStat;
use crate::info::page_faults_stat::PageFaultsStat;

/// ProcInfo contains current process's information.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcInfo {
    #[serde(flatten)]
    pub node_common: NodeCommon,
    #[serde(rename = "pid", skip_serializing_if = "is_zero_i32")]
    pub pid: i32,
    #[serde(rename = "is_background", skip_serializing_if = "is_false")]
    pub is_background: bool,
    #[serde(rename = "cpu_percent", skip_serializing_if = "is_zero_f64")]
    pub cpu_percent: f64,
    #[serde(rename = "children_pids", skip_serializing_if = "Vec::is_empty")]
    pub children_pi_ds: Vec<i32>,
    #[serde(rename = "cmd_line", skip_serializing_if = "String::is_empty")]
    pub cmd_line: String,
    #[serde(rename = "num_connections", skip_serializing_if = "is_zero_i64")]
    pub num_connections: i64,
    #[serde(rename = "create_time", skip_serializing_if = "is_zero_i64")]
    pub create_time: i64,
    #[serde(rename = "cwd", skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(rename = "exec_path", skip_serializing_if = "String::is_empty")]
    pub exec_path: String,
    #[serde(rename = "gids", skip_serializing_if = "Vec::is_empty")]
    pub gi_ds: Vec<i32>,
    // omitempty has no effect on a struct: always written
    #[serde(rename = "iocounters")]
    pub io_counters: IOCountersStat,
    #[serde(rename = "is_running", skip_serializing_if = "is_false")]
    pub is_running: bool,
    #[serde(rename = "mem_info")]
    pub mem_info: MemoryInfoStat,
    #[serde(rename = "mem_maps", skip_serializing_if = "Vec::is_empty")]
    pub mem_maps: Vec<MemoryMapsStat>,
    #[serde(rename = "mem_percent", skip_serializing_if = "is_zero_f32")]
    pub mem_percent: f32,
    #[serde(rename = "name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "nice", skip_serializing_if = "is_zero_i32")]
    pub nice: i32,
    #[serde(rename = "num_ctx_switches")]
    pub num_ctx_switches: NumCtxSwitchesStat,
    #[serde(rename = "num_fds", skip_serializing_if = "is_zero_i32")]
    pub num_f_ds: i32,
    #[serde(rename = "num_threads", skip_serializing_if = "is_zero_i32")]
    pub num_threads: i32,
    #[serde(rename = "page_faults")]
    pub page_faults: PageFaultsStat,
    #[serde(rename = "ppid", skip_serializing_if = "is_zero_i32")]
    pub ppid: i32,
    #[serde(rename = "status", skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(rename = "tgid", skip_serializing_if = "is_zero_i32")]
    pub tgid: i32,
    #[serde(rename = "times")]
    pub times: ProcTimesStat,
    #[serde(rename = "uids", skip_serializing_if = "Vec::is_empty")]
    pub ui_ds: Vec<i32>,
    #[serde(rename = "username", skip_serializing_if = "String::is_empty")]
    pub username: String,
}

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

/// CPUFreqStats CPU frequency stats
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CPUFreqStats {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "CpuinfoCurrentFrequency")]
    pub cpuinfo_current_frequency: Option<u64>,
    #[serde(rename = "CpuinfoMinimumFrequency")]
    pub cpuinfo_minimum_frequency: Option<u64>,
    #[serde(rename = "CpuinfoMaximumFrequency")]
    pub cpuinfo_maximum_frequency: Option<u64>,
    #[serde(rename = "CpuinfoTransitionLatency")]
    pub cpuinfo_transition_latency: Option<u64>,
    #[serde(rename = "ScalingCurrentFrequency")]
    pub scaling_current_frequency: Option<u64>,
    #[serde(rename = "ScalingMinimumFrequency")]
    pub scaling_minimum_frequency: Option<u64>,
    #[serde(rename = "ScalingMaximumFrequency")]
    pub scaling_maximum_frequency: Option<u64>,
    #[serde(rename = "AvailableGovernors")]
    pub available_governors: String,
    #[serde(rename = "Driver")]
    pub driver: String,
    #[serde(rename = "Governor")]
    pub governor: String,
    #[serde(rename = "RelatedCpus")]
    pub related_cpus: String,
    #[serde(rename = "SetSpeed")]
    pub set_speed: String,
}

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

/// cpu.TimesStat as gopsutil's process.Times fills it (user, system, iowait; the rest stays zero).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcTimesStat {
    #[serde(rename = "cpu")]
    pub cpu: String,
    #[serde(rename = "user")]
    pub user: f64,
    #[serde(rename = "system")]
    pub system: f64,
    #[serde(rename = "idle")]
    pub idle: f64,
    #[serde(rename = "nice")]
    pub nice: f64,
    #[serde(rename = "iowait")]
    pub iowait: f64,
    #[serde(rename = "irq")]
    pub irq: f64,
    #[serde(rename = "softirq")]
    pub softirq: f64,
    #[serde(rename = "steal")]
    pub steal: f64,
    #[serde(rename = "guest")]
    pub guest: f64,
    #[serde(rename = "guestNice")]
    pub guest_nice: f64,
}

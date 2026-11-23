use crate::perf::dur_ns::dur_ns;
use crate::info::dur_ns_vec;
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

/// GCStats collect information about recent garbage collections.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GCStats {
    #[serde(rename = "last_gc")]
    pub last_gc: Timestamp, // time of last collection
    #[serde(rename = "num_gc")]
    pub num_gc: i64, // number of garbage collections
    #[serde(rename = "pause_total", with = "dur_ns")]
    pub pause_total: StdDuration, // total pause for all collections
    #[serde(rename = "pause", with = "dur_ns_vec")]
    pub pause: Vec<StdDuration>, // pause history
    #[serde(rename = "pause_end")]
    pub pause_end: Vec<Timestamp>, // pause end times history
}

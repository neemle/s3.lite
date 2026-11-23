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

/// TimedAction contains a number of actions and their accumulated duration in nanoseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimedAction {
    #[serde(rename = "count")]
    pub count: u64,
    #[serde(rename = "acc_time_ns")]
    pub acc_time: u64,
    #[serde(rename = "min_ns", skip_serializing_if = "is_zero_u64")]
    pub min_time: u64,
    #[serde(rename = "max_ns", skip_serializing_if = "is_zero_u64")]
    pub max_time: u64,
    #[serde(rename = "bytes", skip_serializing_if = "is_zero_u64")]
    pub bytes: u64,
}

impl TimedAction {
/// Avg returns the average time spent on the action.
    pub fn avg(&self) -> StdDuration {
        if self.count == 0 {
            return StdDuration::default();
        }
        StdDuration::from_nanos(self.acc_time / self.count)
    }
}

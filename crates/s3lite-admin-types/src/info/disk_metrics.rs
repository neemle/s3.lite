use crate::info::is_zero_u32;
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
use crate::info::timed_action::TimedAction;

/// DiskMetrics has the information about XL Storage APIs
/// the number of calls of each API and the moving average of
/// the duration of each API.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskMetrics {
    #[serde(rename = "lastMinute", skip_serializing_if = "HashMap::is_empty")]
    pub last_minute: HashMap<String, TimedAction>,
    #[serde(rename = "apiCalls", skip_serializing_if = "HashMap::is_empty")]
    pub api_calls: HashMap<String, u64>,

    // Captures all data availability errors such as
    // permission denied, faulty disk and timeout errors.
    #[serde(rename = "totalErrorsAvailability", skip_serializing_if = "is_zero_u64")]
    pub total_errors_availability: u64,
    // Captures all timeout only errors
    #[serde(rename = "totalErrorsTimeout", skip_serializing_if = "is_zero_u64")]
    pub total_errors_timeout: u64,
    // Total waiting IOs, tokens and writes/deletes (since 2023)
    #[serde(rename = "totalTokens", skip_serializing_if = "is_zero_u32")]
    pub total_tokens: u32,
    #[serde(rename = "totalWaiting", skip_serializing_if = "is_zero_u32")]
    pub total_waiting: u32,
    #[serde(rename = "totalWrites", skip_serializing_if = "is_zero_u64")]
    pub total_writes: u64,
    #[serde(rename = "totalDeletes", skip_serializing_if = "is_zero_u64")]
    pub total_deletes: u64,
}

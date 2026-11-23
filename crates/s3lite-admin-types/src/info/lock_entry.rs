use crate::perf::dur_ns::dur_ns;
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

// ---------------------------------------------------------------------------
// top locks / profiler (top-commands.go, profiling-commands.go)
// ---------------------------------------------------------------------------

/// LockEntry holds information about client requesting the lock,
/// servers holding the lock, source on the client machine,
/// ID, type(read or write) and time stamp.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockEntry {
    #[serde(rename = "time")]
    pub timestamp: Timestamp, // When the lock was first granted
    #[serde(rename = "elapsed", with = "dur_ns")]
    pub elapsed: StdDuration, // Duration for which lock has been held
    #[serde(rename = "resource")]
    pub resource: String, // Resource contains info like bucket+object
    #[serde(rename = "type")]
    pub type_: String, // Type indicates if 'Write' or 'Read' lock
    #[serde(rename = "source")]
    pub source: String, // Source at which lock was granted
    #[serde(rename = "serverlist")]
    pub server_list: Vec<String>, // List of servers participating in the lock.
    #[serde(rename = "owner")]
    pub owner: String, // Owner UUID indicates server owns the lock.
    #[serde(rename = "id")]
    pub id: String, // UID to uniquely identify request of client.
    // Represents quorum number of servers required to hold this lock, used to look for stale locks.
    #[serde(rename = "quorum")]
    pub quorum: i64,
}

use crate::info::is_zero_i64;
use crate::info::parse_read::sorted_string_map;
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
use crate::info::disk::Disk;
use crate::info::mem_stats::MemStats;
use crate::info::gc_stats::GCStats;

/// ServerInfo holds server information
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerInfo {
    #[serde(rename = "state", skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(rename = "endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "uptime", skip_serializing_if = "is_zero_i64")]
    pub uptime: i64,
    #[serde(rename = "version", skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(rename = "commitID", skip_serializing_if = "String::is_empty")]
    pub commit_id: String,
    #[serde(rename = "network", skip_serializing_if = "HashMap::is_empty")]
    pub network: HashMap<String, String>,
    #[serde(rename = "drives", skip_serializing_if = "Vec::is_empty")]
    pub drives: Vec<Disk>,
    #[serde(rename = "poolNumber", skip_serializing_if = "is_zero_i64")]
    pub pool_number: i64,
    #[serde(rename = "poolNumbers", skip_serializing_if = "Vec::is_empty")]
    pub pool_numbers: Vec<i64>,
    #[serde(rename = "mem_stats")]
    pub mem_stats: MemStats,
    #[serde(rename = "go_max_procs")]
    pub go_max_procs: isize,
    #[serde(rename = "num_cpu")]
    pub num_cpu: isize,
    #[serde(rename = "runtime_version")]
    pub runtime_version: String,
    #[serde(rename = "gc_stats", skip_serializing_if = "Option::is_none")]
    pub gc_stats: Option<GCStats>,
    #[serde(rename = "minio_env_vars", skip_serializing_if = "HashMap::is_empty", serialize_with = "sorted_string_map")]
    pub srv_env_vars: HashMap<String, String>,
    // no omitempty: `"edition":""` is part of every healthinfo server entry
    #[serde(rename = "edition")]
    pub edition: String,
}

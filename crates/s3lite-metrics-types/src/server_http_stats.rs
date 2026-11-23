use crate::cmd::HostPorts;
use s3lite_types::cmd::InsufficientWriteQuorum;
use std::io::BufRead;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::usage::AdminError;
use s3lite_etcd::cmd::ConfigError;
use crate::cmd::DailyAllTierStats;
use serde::Deserialize;
use s3lite_types::cmd::Endpoint;
use s3lite_types::domain::types::ErasureError;
use anyhow::Error;
use s3lite_types::cmd::InsufficientReadQuorum;
use s3lite_metacache::cmd::ListPathOptions;
use s3lite_ports::cmd::LocalDrives;
use crate::cmd::MetricV2;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::domain::types::PeerError;
use anyhow::Result;
use serde::Serialize;
use s3lite_types::cmd::StorageError;
use s3lite_erasure::cmd::count_errs;
use s3lite_types::cmd::is_err_bucket_not_found;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_xl_storage::cmd::open;
use s3lite_types::cmd::os_is_not_exist;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_time::Timestamp;
use chrono::DateTime;
use chrono::Utc;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3client;
use s3lite_grid::internal::grid;
use s3lite_hash::internal::hash;
use crate::internal::http as xhttp;
use crate::internal::logger;
use s3lite_kernel::pkg::env;
use std::sync::LazyLock;
use regex::Regex;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;
use super::*;
use crate::prelude::*;

// serverConnStats holds transferred bytes from/to the server
#[derive(Debug, Clone, Default)]
pub struct ServerConnStats {
    pub internode_input_bytes: u64,
    pub internode_output_bytes: u64,
    pub s3_input_bytes: u64,
    pub s3_output_bytes: u64,
}

// ServerHTTPAPIStats holds total number of HTTP operations from/to the server,
// including the average duration the call was spent.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerHTTPAPIStats {
    #[serde(rename = "apiStats")]
    pub api_stats: HashMap<String, i64>,
}

// ServerHTTPStats holds all type of http operations performed to/from the server
// including their average execution time.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerHTTPStats {
    #[serde(rename = "s3RequestsInQueue")]
    pub s3_requests_in_queue: i32,
    #[serde(rename = "s3RequestsIncoming")]
    pub s3_requests_incoming: u64,
    #[serde(rename = "currentS3Requests")]
    pub current_s3_requests: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Requests")]
    pub total_s3_requests: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Errors")]
    pub total_s3_errors: ServerHTTPAPIStats,
    #[serde(rename = "totalS35xxErrors")]
    pub total_s35xx_errors: ServerHTTPAPIStats,
    #[serde(rename = "totalS34xxErrors")]
    pub total_s34xx_errors: ServerHTTPAPIStats,
    #[serde(rename = "totalS3Canceled")]
    pub total_s3_canceled: ServerHTTPAPIStats,
    #[serde(rename = "totalS3RejectedAuth")]
    pub total_s3_rejected_auth: u64,
    #[serde(rename = "totalS3RejectedTime")]
    pub total_s3_rejected_time: u64,
    #[serde(rename = "totalS3RejectedHeader")]
    pub total_s3_rejected_header: u64,
    #[serde(rename = "totalS3RejectedInvalid")]
    pub total_s3_rejected_invalid: u64,
}

// mapKeysSorted returns the map keys as a sorted slice.
pub fn map_keys_sorted<K: Ord + Clone + std::hash::Hash + Eq, V>(map: &HashMap<K, V>) -> Vec<K> {
    let mut res: Vec<K> = Vec::with_capacity(map.len());
    for k in map.keys() {
        res.push(k.clone());
    }
    res.sort();
    res
}

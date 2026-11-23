use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::config;
use crate::pkg::env;
use s3lite_time::{SignedDuration, parse_signed_duration};

// Config storage class configuration
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "requests_max")]
    pub requests_max: i64,
    #[serde(rename = "cluster_deadline")]
    pub cluster_deadline: SignedDuration,
    #[serde(rename = "cors_allow_origin")]
    pub cors_allow_origin: Vec<String>,
    #[serde(rename = "remote_transport_deadline")]
    pub remote_transport_deadline: SignedDuration,
    #[serde(rename = "list_quorum")]
    pub list_quorum: String,
    #[serde(rename = "replication_priority")]
    pub replication_priority: String,
    #[serde(rename = "replication_max_workers")]
    pub replication_max_workers: i64,
    #[serde(rename = "replication_max_lrg_workers")]
    pub replication_max_l_workers: i64,
    #[serde(rename = "transition_workers")]
    pub transition_workers: i64,
    #[serde(rename = "stale_uploads_cleanup_interval")]
    pub stale_uploads_cleanup_interval: SignedDuration,
    #[serde(rename = "stale_uploads_expiry")]
    pub stale_uploads_expiry: SignedDuration,
    #[serde(rename = "delete_cleanup_interval")]
    pub delete_cleanup_interval: SignedDuration,
    #[serde(rename = "enable_odirect")]
    pub enable_o_direct: bool,
    #[serde(rename = "gzip_objects")]
    pub gzip_objects: bool,
    #[serde(rename = "root_access")]
    pub root_access: bool,
    #[serde(rename = "sync_events")]
    pub sync_events: bool,
    #[serde(rename = "object_max_versions")]
    pub object_max_versions: i64,
}

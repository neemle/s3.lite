//! madmin-go shim: replication diff / MRF types (replication.go) -- site/bucket replication helpers
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::Error;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;

// ReplDiffOpts holds options for the replication diff call
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplDiffOpts {
    #[serde(rename = "ARN")]
    pub arn: String,
    #[serde(rename = "Verbose")]
    pub verbose: bool,
    #[serde(rename = "Prefix")]
    pub prefix: String,
}

// TgtDiffInfo returns status of unreplicated objects
// for the target ARN
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TgtDiffInfo {
    #[serde(rename = "rStatus", default, skip_serializing_if = "String::is_empty")]
    pub replication_status: String, // target replication status
    #[serde(rename = "drStatus", default, skip_serializing_if = "String::is_empty")]
    pub delete_replication_status: String, // target delete replication status
}

// DiffInfo represents relevant replication status and last attempt to replicate
// for the replication targets configured for the bucket
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct DiffInfo {
    #[serde(rename = "object", default)]
    pub object: String,
    #[serde(rename = "versionId", default)]
    pub version_id: String,
    #[serde(rename = "targets", default, skip_serializing_if = "HashMap::is_empty")]
    pub targets: HashMap<String, TgtDiffInfo>,
    #[serde(skip)] // json:"-"
    pub err: Option<Error>,
    #[serde(rename = "rStatus", default, skip_serializing_if = "String::is_empty")]
    pub replication_status: String, // overall replication status
    #[serde(rename = "dStatus", default, skip_serializing_if = "String::is_empty")]
    pub delete_replication_status: String, // overall delete replication status
    #[serde(rename = "replTimestamp", default)]
    pub replication_timestamp: Timestamp,
    #[serde(rename = "lastModified", default)]
    pub last_modified: Timestamp,
    #[serde(rename = "deletemarker", default)]
    pub is_delete_marker: bool,
}

// ReplicationMRF represents MRF backlog for a bucket
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplicationMRF {
    #[serde(rename = "nodeName", default)]
    pub node_name: String,
    #[serde(rename = "bucket", default)]
    pub bucket: String,
    #[serde(rename = "object", default)]
    pub object: String,
    #[serde(rename = "versionId", default)]
    pub version_id: String,
    #[serde(rename = "retryCount", default)]
    pub retry_count: i32,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub err: String,
}

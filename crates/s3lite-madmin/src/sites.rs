//! madmin-go shim: replication diff / MRF types (replication.go) -- site/bucket replication helpers
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use chrono::{DateTime, Utc};
use super::*;

// ReplDiffOpts holds options for `mc replicate diff` command
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplDiffOpts {
    pub ARN: String,
    pub Verbose: bool,
    pub Prefix: String,
}

// TgtDiffInfo returns status of unreplicated objects
// for the target ARN
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TgtDiffInfo {
    #[serde(rename = "rStatus", default, skip_serializing_if = "String::is_empty")]
    pub ReplicationStatus: String, // target replication status
    #[serde(rename = "drStatus", default, skip_serializing_if = "String::is_empty")]
    pub DeleteReplicationStatus: String, // target delete replication status
}

// DiffInfo represents relevant replication status and last attempt to replicate
// for the replication targets configured for the bucket
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct DiffInfo {
    #[serde(rename = "object", default)]
    pub Object: String,
    #[serde(rename = "versionId", default)]
    pub VersionID: String,
    #[serde(rename = "targets", default, skip_serializing_if = "HashMap::is_empty")]
    pub Targets: HashMap<String, TgtDiffInfo>,
    #[serde(skip)] // json:"-"
    pub Err: Option<Error>,
    #[serde(rename = "rStatus", default, skip_serializing_if = "String::is_empty")]
    pub ReplicationStatus: String, // overall replication status
    #[serde(rename = "dStatus", default, skip_serializing_if = "String::is_empty")]
    pub DeleteReplicationStatus: String, // overall delete replication status
    #[serde(rename = "replTimestamp", default)]
    pub ReplicationTimestamp: crate::domain::kernel::gotime::Time,
    #[serde(rename = "lastModified", default)]
    pub LastModified: crate::domain::kernel::gotime::Time,
    #[serde(rename = "deletemarker", default)]
    pub IsDeleteMarker: bool,
}

// ReplicationMRF represents MRF backlog for a bucket
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplicationMRF {
    #[serde(rename = "nodeName", default)]
    pub NodeName: String,
    #[serde(rename = "bucket", default)]
    pub Bucket: String,
    #[serde(rename = "object", default)]
    pub Object: String,
    #[serde(rename = "versionId", default)]
    pub VersionID: String,
    #[serde(rename = "retryCount", default)]
    pub RetryCount: i32,
    #[serde(rename = "error", default, skip_serializing_if = "String::is_empty")]
    pub Err: String,
}

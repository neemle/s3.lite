use crate::prelude::*;
use s3lite_time::Timestamp;

/// ResyncTarget is a struct representing the Target reset ID where target is identified by its Arn
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncTarget {
    #[serde(rename = "arn")]
    pub arn: String,
    #[serde(rename = "resetid")]
    pub reset_id: String,
    #[serde(rename = "startTime", with = "s3lite_time::rfc3339_field")]
    pub start_time: Timestamp,
    #[serde(rename = "endTime", with = "s3lite_time::rfc3339_field")]
    pub end_time: Timestamp,
    /// Status of resync operation
    #[serde(rename = "resyncStatus", default, skip_serializing_if = "String::is_empty")]
    pub resync_status: String,
    /// Completed size in bytes
    #[serde(rename = "completedReplicationSize")]
    pub replicated_size: i64,
    /// Failed size in bytes
    #[serde(rename = "failedReplicationSize")]
    pub failed_size: i64,
    /// Total number of failed operations
    #[serde(rename = "failedReplicationCount")]
    pub failed_count: i64,
    /// Total number of failed operations
    #[serde(rename = "replicationCount")]
    pub replicated_count: i64,
    /// Last bucket/object replicated.
    #[serde(rename = "bucket", default, skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "object", default, skip_serializing_if = "String::is_empty")]
    pub object: String,
}

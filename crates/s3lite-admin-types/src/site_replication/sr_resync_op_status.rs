use serde::{Deserialize, Serialize};
use crate::site_replication::ResyncBucketStatus;

/// SRResyncOpStatus - status of resync operation
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRResyncOpStatus {
    #[serde(rename = "op")]
    pub op_type: String, // one of "start" or "cancel"
    #[serde(rename = "id")]
    pub resync_id: String,
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "buckets")]
    pub buckets: Vec<ResyncBucketStatus>,
    #[serde(rename = "errorDetail", skip_serializing_if = "String::is_empty")]
    pub err_detail: String,
}

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Resync
// ---------------------------------------------------------------------------------------------

/// ResyncBucketStatus - status of resync operation for a bucket
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResyncBucketStatus {
    #[serde(rename = "bucket")]
    pub bucket: String,
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "errorDetail", skip_serializing_if = "String::is_empty")]
    pub err_detail: String,
}

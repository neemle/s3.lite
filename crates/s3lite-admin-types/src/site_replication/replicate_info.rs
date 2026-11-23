use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Batch job replicate info (assigned to this file by the shim plan; lives in admin_types metrics.go upstream)
// ---------------------------------------------------------------------------------------------

/// ReplicateInfo - batch job replicate progress info
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplicateInfo {
    // Last bucket/object batch replicated
    #[serde(rename = "lastBucket")]
    pub bucket: String,
    #[serde(rename = "lastObject")]
    pub object: String,

    // Verbose information
    #[serde(rename = "objects")]
    pub objects: i64,
    #[serde(rename = "objectsFailed")]
    pub objects_failed: i64,
    #[serde(rename = "deleteMarkers")]
    pub delete_markers: i64,
    #[serde(rename = "deleteMarkersFailed")]
    pub delete_markers_failed: i64,
    #[serde(rename = "bytesTransferred")]
    pub bytes_transferred: i64,
    #[serde(rename = "bytesFailed")]
    pub bytes_failed: i64,
}

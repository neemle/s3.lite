use serde::{Deserialize, Serialize};

// KeyRotationInfo - batch key rotation progress info
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyRotationInfo {
    // Last bucket/object key rotated
    #[serde(rename = "lastBucket", default)]
    pub bucket: String,
    #[serde(rename = "lastObject", default)]
    pub object: String,

    // Verbose information
    #[serde(rename = "objects", default)]
    pub objects: i64,
    #[serde(rename = "objectsFailed", default)]
    pub objects_failed: i64,
}

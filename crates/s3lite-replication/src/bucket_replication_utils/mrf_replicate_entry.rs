use crate::prelude::*;

/// MRFReplicateEntry mrf entry to save to disk
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MRFReplicateEntry {
    #[serde(rename = "bucket", alias = "b")]
    pub bucket: String,
    #[serde(rename = "object", alias = "o")]
    pub object: String,
    #[serde(skip, default)]
    pub version_id: String, // json:"-"
    #[serde(rename = "retryCount", alias = "rc")]
    pub retry_count: i32,
    #[serde(skip, default)]
    pub sz: i64, // json:"-"
}

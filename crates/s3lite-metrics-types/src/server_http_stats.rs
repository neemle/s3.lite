use serde::Deserialize;
use serde::Serialize;
use std::collections::HashMap;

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

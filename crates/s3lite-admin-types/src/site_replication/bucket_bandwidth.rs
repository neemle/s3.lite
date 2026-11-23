use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

/// BucketBandwidth has default bandwidth limit per bucket in bytes/sec
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketBandwidth {
    #[serde(rename = "bandwidthLimitPerBucket")]
    pub limit: u64,
    #[serde(rename = "set")]
    pub is_set: bool,
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
}

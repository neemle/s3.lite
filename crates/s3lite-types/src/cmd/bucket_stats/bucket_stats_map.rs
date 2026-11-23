use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::cmd::bucket_stats::BucketStats;

/// BucketStatsMap captures bucket statistics for all buckets
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BucketStatsMap {
    #[serde(rename = "Stats")]
    pub stats: HashMap<String, BucketStats>,
    #[serde(rename = "Timestamp")]
    pub timestamp: Timestamp,
}

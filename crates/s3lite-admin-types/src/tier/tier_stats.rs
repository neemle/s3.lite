use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Tier stats (data usage info)
// ---------------------------------------------------------------------------

/// TierStats returns per-tier stats of all configured tiers (incl. internal hot tier)
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierStats {
    #[serde(rename = "totalSize")]
    pub total_size: u64,
    #[serde(rename = "numVersions")]
    pub num_versions: i64,
    #[serde(rename = "numObjects")]
    pub num_objects: i64,
}

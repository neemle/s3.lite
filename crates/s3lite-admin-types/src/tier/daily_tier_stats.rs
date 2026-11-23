use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::tier::tier_stats::TierStats;

/// DailyTierStats is used to return per tier stats for the last 24hrs, hourly granularity
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyTierStats {
    #[serde(rename = "Bins")]
    pub bins: [TierStats; 24],
    #[serde(rename = "UpdatedAt")]
    pub updated_at: Timestamp,
}

use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::tier::tier_stats::TierStats;
use crate::tier::daily_tier_stats::DailyTierStats;

/// TierInfo contains tier name, type and statistics
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierInfo {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Type")]
    pub type_: String,
    #[serde(rename = "Stats")]
    pub stats: TierStats,
    #[serde(rename = "DailyStats")]
    pub daily_stats: DailyTierStats,
}

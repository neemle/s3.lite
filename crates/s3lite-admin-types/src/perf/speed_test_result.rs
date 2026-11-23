use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use crate::perf::speed_test_stats::SpeedTestStats;

/// SpeedTestResult - result of an object speedtest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestResult {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "servers")]
    pub servers: isize,
    #[serde(rename = "disks")]
    pub disks: usize,
    #[serde(rename = "size")]
    pub size: isize,
    #[serde(rename = "concurrent")]
    pub concurrent: isize,
    #[serde(rename = "PUTStats")]
    pub put_stats: SpeedTestStats,
    #[serde(rename = "GETStats")]
    pub get_stats: SpeedTestStats,
}

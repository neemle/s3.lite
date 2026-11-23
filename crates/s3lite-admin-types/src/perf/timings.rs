use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Client perf (client -> server "dev null" test)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Timings / TimeDurations
// ---------------------------------------------------------------------------

/// Timings captures all latency metrics (milliseconds).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timings {
    #[serde(rename = "avg")]
    pub avg: u64, // Average duration per sample
    #[serde(rename = "p50")]
    pub p50: u64, // 50th %ile
    #[serde(rename = "p75")]
    pub p75: u64, // 75th %ile
    #[serde(rename = "p95")]
    pub p95: u64, // 95th %ile
    #[serde(rename = "p99")]
    pub p99: u64, // 99th %ile
    #[serde(rename = "p999")]
    pub p999: u64, // 99.9th %ile
    #[serde(rename = "l5p")]
    pub long5p: u64, // Average duration of the longest 5%
    #[serde(rename = "s5p")]
    pub short5p: u64, // Average duration of the shortest 5%
    #[serde(rename = "max")]
    pub max: u64, // Highest duration
    #[serde(rename = "min")]
    pub min: u64, // Lowest duration
    #[serde(rename = "sdev")]
    pub std_dev: u64, // Standard deviation among all samples
    #[serde(rename = "range")]
    pub range: u64, // The spread between the smallest and the largest duration
}

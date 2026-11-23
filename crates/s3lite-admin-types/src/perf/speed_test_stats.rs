use crate::perf::nil_when::empty_when_nil;
use crate::perf::nil_when::nil_when_empty;
use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use crate::perf::timings::Timings;
use crate::perf::speed_test_stat_server::SpeedTestStatServer;

/// SpeedTestStats - throughput / latency of GET or PUT operations.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestStats {
    #[serde(rename = "throughputPerSec")]
    pub throughput_per_sec: u64,
    #[serde(rename = "objectsPerSec")]
    pub objects_per_sec: u64,
    #[serde(rename = "responseTime")]
    pub response: Timings,
    #[serde(rename = "ttfb")]
    pub ttfb: Timings,
    #[serde(rename = "servers", serialize_with = "nil_when_empty", deserialize_with = "empty_when_nil")]
    pub servers: Vec<SpeedTestStatServer>,
}

use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Object speedtest
// ---------------------------------------------------------------------------

/// SpeedTestStatServer - stats of a server in a speedtest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestStatServer {
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "throughputPerSec")]
    pub throughput_per_sec: u64,
    #[serde(rename = "objectsPerSec")]
    pub objects_per_sec: u64,
    #[serde(rename = "err")]
    pub err: String,
}

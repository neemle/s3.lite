use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};

/// DrivePerf - result of the speed test of a single drive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrivePerf {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "readThroughput")]
    pub read_throughput: u64,
    #[serde(rename = "writeThroughput")]
    pub write_throughput: u64,
    #[serde(rename = "error", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

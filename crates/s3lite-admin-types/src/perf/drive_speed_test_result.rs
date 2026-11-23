use std::time::Duration as StdDuration;
use serde::{Deserialize, Serialize};
use crate::perf::drive_perf::DrivePerf;

/// DriveSpeedTestResult - result of the drive speed test of one node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriveSpeedTestResult {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "endpoint")]
    pub endpoint: String,
    #[serde(rename = "drivePerf", skip_serializing_if = "Vec::is_empty")]
    pub drive_perf: Vec<DrivePerf>,
    #[serde(rename = "string", skip_serializing_if = "String::is_empty")]
    pub error: String,
}

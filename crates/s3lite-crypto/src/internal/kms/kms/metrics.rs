use super::latency_by_nanoseconds;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

// Metrics is a structure containing KMS metrics.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metrics {
    #[serde(rename = "kms_req_success")]
    pub req_ok: u64, // Number of requests that succeeded
    #[serde(rename = "kms_req_error")]
    pub req_err: u64, // Number of requests that failed with a defined error
    #[serde(rename = "kms_req_failure")]
    pub req_fail: u64, // Number of requests that failed with an undefined error
    #[serde(rename = "kms_resp_time", with = "latency_by_nanoseconds")]
    pub latency: HashMap<Duration, u64>, // Latency histogram of all requests
}

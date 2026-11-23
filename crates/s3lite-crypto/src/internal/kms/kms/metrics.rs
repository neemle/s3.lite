use super::latency_by_nanoseconds;
use crate::internal::kms::conn::{Conn, DEK, Type};
use crate::internal::kms::context::Context;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::internal::kms::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use crate::internal::admin_types;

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

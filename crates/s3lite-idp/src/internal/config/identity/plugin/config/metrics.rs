use crate::pkg::net as xnet;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use base64::Engine;
use chrono::DurationRound;
use sha1::Digest;
use tokio_util::sync::CancellationToken;
use crate::internal::{arn, config};
use crate::internal::config::endpoint::EndpointProbe;
use crate::internal::config::{HelpKV, HelpKVS, KV, KVS};
use crate::pkg::env;
use anyhow::anyhow;
use std::time::Duration;

// Metrics contains metrics about the authentication plugin service.
#[derive(Clone, Default)]
pub struct Metrics {
    pub last_reachable_secs: f64,
    pub last_unreachable_secs: f64,

    // Last whole minute stats
    pub total_requests: i64,
    pub failed_requests: i64,
    pub avg_succ_rtt_ms: f64,
    pub max_succ_rtt_ms: f64,
}

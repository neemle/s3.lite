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

#[derive(Clone, Default)]
pub(crate) struct ServiceRTTMinuteStats {
    pub stats_time: Timestamp,
    pub rtt_ms_sum: f64,
    pub max_rtt_ms: f64,
    pub success_request_count: i64,
    pub failed_request_count: i64,
}

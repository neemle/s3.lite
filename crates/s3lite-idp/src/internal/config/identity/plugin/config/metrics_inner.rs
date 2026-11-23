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
use crate::internal::config::identity::plugin::config::service_rtt_minute_stats::ServiceRTTMinuteStats;

pub(crate) struct MetricsInner {
    pub last_check_success: Timestamp,
    pub last_check_failure: Timestamp,
    pub last_full_minute: ServiceRTTMinuteStats,
    pub current_minute: ServiceRTTMinuteStats,
}

impl MetricsInner {
// Assumes the caller has h.Lock()'ed
    pub(crate) fn update_last_full_minute(&mut self, curr_req_minute: Timestamp) {
        // Assumes the caller has h.Lock()'ed
        self.last_full_minute = self.current_minute.clone();
        self.current_minute = ServiceRTTMinuteStats {
            stats_time: curr_req_minute,
            ..Default::default()
        };
    }
}

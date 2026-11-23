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
use crate::internal::config::identity::plugin::config::id_plugin::new;
use crate::internal::config::identity::plugin::config::service_rtt_minute_stats::ServiceRTTMinuteStats;
use crate::internal::config::identity::plugin::config::metrics_inner::MetricsInner;

// sync.Mutex embedded in Go struct -> Mutex wrapping the guarded fields
pub struct PluginMetrics {
    pub(crate) mutex: parking_lot::Mutex<MetricsInner>,
}

impl PluginMetrics {
pub(super) fn new() -> PluginMetrics {
        PluginMetrics {
            mutex: parking_lot::Mutex::new(MetricsInner {
                last_check_success: Timestamp::epoch(),
                last_check_failure: Timestamp::epoch(),
                last_full_minute: ServiceRTTMinuteStats::default(),
                current_minute: ServiceRTTMinuteStats::default(),
            }),
        }
    }

pub(crate) fn set_conn_success(&self, req_start_time: Timestamp) {
        let mut guard = self.mutex.lock();
        guard.last_check_success = req_start_time;
    }

pub(crate) fn set_conn_failure(&self, req_start_time: Timestamp) {
        let mut guard = self.mutex.lock();
        guard.last_check_failure = req_start_time;
    }

pub fn accum_request_rtt(&self, req_start_time: Timestamp, rtt_ms: f64, is_success: bool) {
        let mut guard = self.mutex.lock();

        // Update connectivity times
        if is_success {
            if req_start_time > guard.last_check_success {
                guard.last_check_success = req_start_time;
            }
        } else if req_start_time > guard.last_check_failure {
            guard.last_check_failure = req_start_time;
        }

        // Round the request time *down* to whole minute.
        let req_time_minute = Timestamp(req_start_time.duration_trunc(chrono::Duration::minutes(1)).unwrap_or(req_start_time.0));
        if req_time_minute > guard.current_minute.stats_time {
            // Drop the last full minute now, since we got a request for a time we
            // are not yet tracking.
            guard.update_last_full_minute(req_time_minute);
        }
        
        let entry: &mut ServiceRTTMinuteStats = if req_time_minute == guard.current_minute.stats_time {
            &mut guard.current_minute
        } else if req_time_minute == guard.last_full_minute.stats_time {
            &mut guard.last_full_minute
        } else {
            // This request is too old, it should never happen, ignore it as we
            // cannot return an error.
            return;
        };

        // Update stats
        if is_success {
            if entry.max_rtt_ms < rtt_ms {
                entry.max_rtt_ms = rtt_ms;
            }
            entry.rtt_ms_sum += rtt_ms;
            entry.success_request_count += 1;
        } else {
            entry.failed_request_count += 1;
        }
    }
}

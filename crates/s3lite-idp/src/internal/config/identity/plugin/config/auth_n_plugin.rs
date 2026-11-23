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
use crate::internal::config::identity::plugin::config::constants::{HEALTH_CHECK_INTERVAL, HEALTH_CHECK_TIMEOUT};
use crate::internal::config::identity::plugin::config::id_plugin::success_of;
use crate::internal::config::identity::plugin::config::plugin_metrics::PluginMetrics;
use crate::internal::config::identity::plugin::config::auth_n_error_response::AuthNErrorResponse;
use crate::internal::config::identity::plugin::config::auth_n_response::AuthNResponse;
use crate::internal::config::identity::plugin::config::metrics::Metrics;

// AuthNPlugin - implements pluggable authentication via webhook.
pub struct AuthNPlugin {
    pub(crate) url: xnet::URL,
    pub(crate) auth_token: String,
    pub(crate) close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>,
    pub(crate) role_policy: String,
    pub(crate) role_arn: arn::ARN,
    pub(crate) client: reqwest::Client,
    pub(crate) shutdown_ctx: CancellationToken,
    pub service_metrics: Arc<PluginMetrics>,
}

impl AuthNPlugin {
// Authenticate authenticates the token with the external hook endpoint and
    // returns a parent user, max expiry duration for the authentication and a set
    // of claims.
    // NOTE: Go allows a nil receiver (returns empty AuthNResponse); callers holding
    // Option<Arc<AuthNPlugin>> must handle None the same way.
    pub async fn authenticate(&self, role_arn: arn::ARN, token: &str) -> Result<AuthNResponse> {
        if role_arn != self.role_arn {
            return Err(anyhow!("Invalid role ARN value: {}", role_arn.string()));
        }

        let mut endpoint_url = url::Url::parse(&self.url.string())?;
        {
            let mut pairs: Vec<(String, String)> = endpoint_url.query_pairs().into_owned().collect();
            pairs.retain(|(k, _)| k != "token");
            pairs.push(("token".to_string(), token.to_string()));
            pairs.sort();
            endpoint_url.query_pairs_mut().clear().extend_pairs(pairs.iter());
        }

        let mut request = self.client.post(endpoint_url.to_string()).timeout(Duration::from_secs(5));

        if self.auth_token != "" {
            request = request.header("Authorization", self.auth_token.clone());
        }

        let response = self.send_timed(request).await?;
        self.decode_response(response).await
    }

// sendTimed - sends the request and records its round trip time in the service metrics.
    async fn send_timed(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let req_start_time = Timestamp::now();
        let t0 = std::time::Instant::now();
        let resp = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                self.service_metrics.accum_request_rtt(req_start_time, 0.0, false);
                return Err(error.into());
            }
        };
        let req_dur_nanos = t0.elapsed().as_nanos() as i64;
        self.service_metrics
            .accum_request_rtt(req_start_time, req_dur_nanos as f64 / 1e6, true);
        Ok(resp)
    }

// decodeResponse - the outcome of an authentication from the response of the plugin.
    async fn decode_response(&self, resp: reqwest::Response) -> Result<AuthNResponse> {
        let status = resp.status().as_u16();
        // defer o.args.CloseRespFn(resp.Body) -- body is consumed below
        match status {
            200 => {
                let result = success_of(resp).await?;
                Ok(AuthNResponse { success: Some(result), failure: None })
            }

            403 => {
                let result: AuthNErrorResponse = resp.json().await?;
                Ok(AuthNResponse {
                    success: None,
                    failure: Some(result),
                })
            }

            _ => {
                if let Some(f) = &self.close_resp_fn {
                    f(resp);
                }
                Err(anyhow!("Invalid status code {} from auth plugin", status))
            }
        }
    }

// GetRoleInfo - returns ARN to policies map.
    pub fn get_role_info(&self) -> HashMap<arn::ARN, String> {
        let mut values = HashMap::new();
        values.insert(self.role_arn.clone(), self.role_policy.clone());
        values
    }

// checkConnectivity returns true if we are able to connect to the plugin
    // service.
    pub async fn check_connectivity(&self, ctx: &CancellationToken) -> bool {
        // ctx, cancel := context.WithTimeout(ctx, healthCheckTimeout)
        let mut request = self.client.head(self.url.string()).timeout(HEALTH_CHECK_TIMEOUT);

        if self.auth_token != "" {
            request = request.header("Authorization", self.auth_token.clone());
        }

        let response = tokio::select! {
            result = request.send() => result,
            _ = ctx.cancelled() => return false,
        };
        let Ok(response) = response else { return false };
        if let Some(f) = &self.close_resp_fn {
            f(response);
        }
        true
    }
}

impl AuthNPlugin {
pub async fn do_periodic_health_check(&self) {
        let mut ticker = tokio::time::interval(HEALTH_CHECK_INTERVAL);
        ticker.tick().await; // Go's ticker does not fire immediately

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    let now = Timestamp::now();
                    let is_connected = self.check_connectivity(&self.shutdown_ctx).await;
                    if is_connected {
                        self.service_metrics.set_conn_success(now);
                    } else {
                        self.service_metrics.set_conn_failure(now);
                    }
                }
                _ = self.shutdown_ctx.cancelled() => {
                    return;
                }
            }
        }
    }
}

impl AuthNPlugin {
// Metrics reports metrics related to plugin service reachability and stats for the last whole minute
    // NOTE: Go returns empty Metrics for a nil receiver ("not configured"); callers with
    // Option<Arc<AuthNPlugin>> should use Metrics::default() for None.
    pub fn metrics(&self) -> Metrics {
        let guard = self.service_metrics.mutex.lock();
        let last_minute = &guard.last_full_minute;
        let mut avg: f64 = 0.0;
        if last_minute.success_request_count > 0 {
            avg = last_minute.rtt_ms_sum / last_minute.success_request_count as f64;
        }
        let now = Timestamp::now();
        Metrics {
            last_reachable_secs: (now - guard.last_check_success).num_nanoseconds().unwrap_or(i64::MAX) as f64 / 1e9,
            last_unreachable_secs: (now - guard.last_check_failure).num_nanoseconds().unwrap_or(i64::MAX) as f64 / 1e9,
            total_requests: last_minute.failed_request_count + last_minute.success_request_count,
            failed_requests: last_minute.failed_request_count,
            avg_succ_rtt_ms: avg,
            max_succ_rtt_ms: last_minute.max_rtt_ms,
        }
    }
}

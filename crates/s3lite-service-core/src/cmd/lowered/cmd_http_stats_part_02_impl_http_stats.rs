//! Items lowered out of `cmd/http_stats/part_02_impl_http_stats` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use crate::cmd::HTTPAPIStats;
use crate::cmd::HTTPStats;
use crate::cmd::HTTP_REQUESTS_DURATION;
use std::collections::HashMap;
use crate::cmd::ResponseClass;
use crate::cmd::ServerHTTPAPIStats;
use crate::cmd::ServerHTTPStats;
use std::sync::atomic::Ordering;
use crate::internal::http as xhttp;

impl HTTPStats {
    pub fn load_requests_in_queue(&self) -> i32 {
        self.s3_requests_in_queue.load(Ordering::SeqCst)
    }

    pub fn add_requests_in_queue(&self, delta: i32) {
        self.s3_requests_in_queue.fetch_add(delta, Ordering::SeqCst);
    }

    pub fn inc_s3_requests_incoming(&self) {
        // Golang automatically resets to zero if this overflows
        self.s3_requests_incoming.fetch_add(1, Ordering::SeqCst);
    }

    // Converts http stats into struct to be sent back to the client.
    pub fn to_server_http_stats(&self, to_lower_keys: bool) -> ServerHTTPStats {
        let api_stats = |stats: &HTTPAPIStats| ServerHTTPAPIStats { api_stats: api_stats_to_i64(stats.load(to_lower_keys)) };
        ServerHTTPStats {
            s3_requests_incoming: self.s3_requests_incoming.swap(0, Ordering::SeqCst),
            s3_requests_in_queue: self.s3_requests_in_queue.load(Ordering::SeqCst),
            total_s3_rejected_auth: self.rejected_requests_auth.load(Ordering::SeqCst),
            total_s3_rejected_time: self.rejected_requests_time.load(Ordering::SeqCst),
            total_s3_rejected_header: self.rejected_requests_header.load(Ordering::SeqCst),
            total_s3_rejected_invalid: self.rejected_requests_invalid.load(Ordering::SeqCst),
            current_s3_requests: api_stats(&self.current_s3_requests),
            total_s3_requests: api_stats(&self.total_s3_requests),
            total_s3_errors: api_stats(&self.total_s3_errors),
            total_s34xx_errors: api_stats(&self.total_s34xx_errors),
            total_s35xx_errors: api_stats(&self.total_s35xx_errors),
            total_s3_canceled: api_stats(&self.total_s3_canceled),
        }
    }

    // Update statistics from http request and response data
    pub fn update_stats(&self, api: &str, response: &xhttp::ResponseStats) {
        self.total_s3_requests.inc(api);

        // Increment the prometheus http request response histogram with appropriate label
        HTTP_REQUESTS_DURATION.with_label_values(&[api]).observe(response.ttfb().as_secs_f64());

        match ResponseClass::of_status(response.status_code() as i32) {
            ResponseClass::Unrecorded => {}
            ResponseClass::Canceled => self.total_s3_canceled.inc(api),
            ResponseClass::ClientError => {
                self.total_s3_errors.inc(api);
                self.total_s34xx_errors.inc(api);
            }
            ResponseClass::ServerError => {
                self.total_s3_errors.inc(api);
                self.total_s35xx_errors.inc(api);
            }
        }
    }
}

// Prepare new HTTPStats structure
pub(crate) fn new_http_stats() -> Arc<HTTPStats> {
    Arc::new(HTTPStats::default())
}

// apiStatsToI64 widens the per-API counters (isize) to the admin API's i64 map.
pub(crate) fn api_stats_to_i64(counters: HashMap<String, isize>) -> HashMap<String, i64> {
    counters.into_iter().map(|(api, count)| (api, count as i64)).collect()
}

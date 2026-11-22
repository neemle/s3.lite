use std::sync::Arc;
use crate::BUCKET_HTTP_REQUESTS_DURATION;
use crate::ResponseClass::Canceled;
use crate::ResponseClass::ClientError;
use std::collections::HashMap;
use crate::ResponseClass::ServerError;
use crate::ResponseClass::Unrecorded;
use s3lite_types::reloc::api_errors::http_status;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use crate::internal::http as xhttp;





// How a finished request counts in the error statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseClass {
    // Not an error: the response is only counted in the request total.
    Unrecorded,
    // 499 is a good error, shall be counted as canceled.
    Canceled,
    ClientError,
    ServerError,
}

impl ResponseClass {
    pub fn of_status(status_code: i32) -> Self {
        if status_code == 0 {
            Self::Unrecorded
        } else if status_code == 499 {
            Self::Canceled
        } else if status_code >= http_status(::http::StatusCode::INTERNAL_SERVER_ERROR) {
            Self::ServerError
        } else if status_code >= http_status(::http::StatusCode::BAD_REQUEST) {
            Self::ClientError
        } else {
            Self::Unrecorded
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BucketHTTPAPIStats {
    pub current_s3_requests: Arc<HTTPAPIStats>,
    pub total_s3_requests: Arc<HTTPAPIStats>,
    pub total_s34xx_errors: Arc<HTTPAPIStats>,
    pub total_s35xx_errors: Arc<HTTPAPIStats>,
    pub total_s3_canceled: Arc<HTTPAPIStats>,
}

impl BucketHTTPAPIStats {
    fn count_response(&self, api: &str, response_class: ResponseClass) {
        match response_class {
            ResponseClass::Unrecorded => {}
            ResponseClass::Canceled => self.total_s3_canceled.inc(api),
            ResponseClass::ClientError => self.total_s34xx_errors.inc(api),
            ResponseClass::ServerError => self.total_s35xx_errors.inc(api),
        }
    }
}

// NOTE(port): embedded sync.RWMutex + map -> single PLRwLock around the map.
#[derive(Debug, Default)]
pub struct BucketHTTPStats {
    pub http_stats: PLRwLock<HashMap<String, BucketHTTPAPIStats>>,
}

pub fn new_bucket_http_stats() -> Arc<BucketHTTPStats> {
    Arc::new(BucketHTTPStats::default())
}

impl BucketHTTPStats {
    pub fn delete(&self, bucket: &str) {
        self.http_stats.write().remove(bucket);
    }

    // A request without a response recorder is an active request, the response of a finished one is counted.
    pub fn update_http_stats(&self, bucket: &str, api: &str, response: Option<&xhttp::ResponseStats>) {
        if let Some(response) = response {
            // Increment the prometheus http request response histogram with API, Bucket
            BUCKET_HTTP_REQUESTS_DURATION.with_label_values(&[api, bucket]).observe(response.ttfb().as_secs_f64());
        }

        let mut http_stats = self.http_stats.write();
        let bucket_stats = http_stats.entry(bucket.to_string()).or_default();

        let Some(response) = response else {
            bucket_stats.current_s3_requests.inc(api);
            return;
        };
        bucket_stats.current_s3_requests.dec(api); // decrement this once we have the response recorder.

        bucket_stats.total_s3_requests.inc(api);
        bucket_stats.count_response(api, ResponseClass::of_status(response.status_code() as i32));
    }

    pub fn load(&self, bucket: &str) -> BucketHTTPAPIStats {
        self.http_stats.read().get(bucket).cloned().unwrap_or_default()
    }
}






// HTTPAPIStats holds statistics information about
// a given API in the requests.
#[derive(Debug, Default)]
pub struct HTTPAPIStats {
    // apiStats + embedded sync.RWMutex
    pub api_stats: PLRwLock<HashMap<String, isize>>,
}

impl HTTPAPIStats {
    // Inc increments the api stats counter.
    pub fn inc(&self, api: &str) {
        *self.api_stats.write().entry(api.to_string()).or_insert(0) += 1;
    }

    // Dec decrements the api stats counter, which never goes below zero.
    pub fn dec(&self, api: &str) {
        if let Some(value) = self.api_stats.write().get_mut(api)
            && *value > 0 {
                *value -= 1;
            }
    }

    // Get returns the current counter on input API string
    pub fn get_value(&self, api: &str) -> isize {
        self.api_stats.read().get(api).copied().unwrap_or(0)
    }

    // Load returns the recorded stats.
    pub fn load(&self, to_lower: bool) -> HashMap<String, isize> {
        self.api_stats.read().iter()
            .map(|(api, count)| (if to_lower { api.to_lowercase() } else { api.clone() }, *count))
            .collect()
    }
}

// HTTPStats holds statistics information about
// HTTP requests made by all clients
#[derive(Debug, Default)]
pub struct HTTPStats {
    pub s3_requests_in_queue: AtomicI32, // ref: https://golang.org/pkg/sync/atomic/#pkg-note-BUG
    pub s3_requests_incoming: AtomicU64,
    pub rejected_requests_auth: AtomicU64,
    pub rejected_requests_time: AtomicU64,
    pub rejected_requests_header: AtomicU64,
    pub rejected_requests_invalid: AtomicU64,
    pub current_s3_requests: HTTPAPIStats,
    pub total_s3_requests: HTTPAPIStats,
    pub total_s3_errors: HTTPAPIStats,
    pub total_s34xx_errors: HTTPAPIStats,
    pub total_s35xx_errors: HTTPAPIStats,
    pub total_s3_canceled: HTTPAPIStats,
}

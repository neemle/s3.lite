//! Items lowered out of `cmd/http_stats/part_01_conn_stats` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use crate::cmd::BUCKET_HTTP_REQUESTS_DURATION;
use crate::cmd::ResponseClass::Canceled;
use crate::cmd::ResponseClass::ClientError;
use std::collections::HashMap;
use crate::cmd::ServerConnStats;
use crate::cmd::ResponseClass::ServerError;
use crate::cmd::ResponseClass::Unrecorded;
use s3lite_types::reloc::api_errors::http_status;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use crate::internal::http as xhttp;

// connStats - Network statistics
// Count total input/output transferred bytes during
// the server's life.
#[derive(Debug, Default)]
pub struct ConnStats {
    pub internode_input_bytes: AtomicU64,
    pub internode_output_bytes: AtomicU64,
    pub s3_input_bytes: AtomicU64,
    pub s3_output_bytes: AtomicU64,
}

impl ConnStats {
    // Increase internode total input bytes
    pub fn inc_internode_input_bytes(&self, n: i64) {
        self.internode_input_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Increase internode total output bytes
    pub fn inc_internode_output_bytes(&self, n: i64) {
        self.internode_output_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Increase S3 total input bytes
    pub fn inc_s3_input_bytes(&self, n: i64) {
        self.s3_input_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Increase S3 total output bytes
    pub fn inc_s3_output_bytes(&self, n: i64) {
        self.s3_output_bytes.fetch_add(n as u64, Ordering::SeqCst);
    }

    // Return connection stats (total input/output bytes and total s3 input/output bytes)
    pub fn to_server_conn_stats(&self) -> ServerConnStats {
        ServerConnStats {
            internode_input_bytes: self.internode_input_bytes.load(Ordering::SeqCst), // Traffic internode received
            internode_output_bytes: self.internode_output_bytes.load(Ordering::SeqCst), // Traffic internode sent
            s3_input_bytes: self.s3_input_bytes.load(Ordering::SeqCst), // Traffic S3 received
            s3_output_bytes: self.s3_output_bytes.load(Ordering::SeqCst), // Traffic S3 sent
            ..Default::default()
        }
    }
}

// Prepare new ConnStats structure
pub fn new_conn_stats() -> Arc<ConnStats> {
    Arc::new(ConnStats::default())
}

#[derive(Debug, Clone, Default)]
pub struct BucketS3RXTX {
    pub s3_input_bytes: u64,
    pub s3_output_bytes: u64,
}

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
    pub fn count_response(&self, api: &str, response_class: ResponseClass) {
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

#[derive(Debug, Default)]
pub struct BucketConnStats {
    pub stats: PLRwLock<HashMap<String, BucketS3RXTX>>,
}

pub fn new_bucket_conn_stats() -> Arc<BucketConnStats> {
    Arc::new(BucketConnStats::default())
}

#[derive(Debug, Clone, Default)]
pub struct InOutBytes {
    pub in_: u64,
    pub out: u64,
}

impl From<&BucketS3RXTX> for InOutBytes {
    fn from(traffic: &BucketS3RXTX) -> Self {
        InOutBytes { in_: traffic.s3_input_bytes, out: traffic.s3_output_bytes }
    }
}

impl BucketConnStats {
    // Increase S3 total input bytes for input bucket
    pub fn inc_s3_input_bytes(&self, bucket: &str, n: i64) {
        self.stats.write().entry(bucket.to_string()).or_default().s3_input_bytes += n as u64;
    }

    // Increase S3 total output bytes for input bucket
    pub fn inc_s3_output_bytes(&self, bucket: &str, n: i64) {
        self.stats.write().entry(bucket.to_string()).or_default().s3_output_bytes += n as u64;
    }

    // Return S3 total input bytes for input bucket
    pub fn get_s3_in_out_bytes(&self) -> Option<HashMap<String, InOutBytes>> {
        let stats = self.stats.read();

        if stats.is_empty() {
            return None;
        }

        Some(stats.iter().map(|(bucket, traffic)| (bucket.clone(), InOutBytes::from(traffic))).collect())
    }

    // Return S3 total input/output bytes for each
    pub fn get_bucket_s3_in_out_bytes(&self, buckets: &[String]) -> Option<HashMap<String, InOutBytes>> {
        let stats = self.stats.read();

        if stats.is_empty() || buckets.is_empty() {
            return None;
        }

        Some(buckets.iter().filter_map(|bucket| stats.get(bucket).map(|traffic| (bucket.clone(), InOutBytes::from(traffic)))).collect())
    }

    // delete metrics once bucket is deleted.
    pub fn delete(&self, bucket: &str) {
        self.stats.write().remove(bucket);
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

//! What a batch job shows of itself, and the Object Lock and tags a pull copies with a version.
#![warn(unused_must_use)]
use super::*;
use s3lite_time::Timestamp;
use crate::{BatchJobExpire, BatchJobKeyRotateV1, BatchJobReplicateV1};
use crate::AppState;
use std::sync::Arc;

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn at(seconds_from_now: i64) -> Timestamp {
    Timestamp::from_secs_nanos(chrono::Utc::now().timestamp() + seconds_from_now, 0)
}

fn lock_enabled() -> objectlock::Retention {
    objectlock::Retention { lock_enabled: true, ..Default::default() }
}

fn multi_map(pairs: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
    pairs.iter().map(|(key, value)| (key.to_string(), vec![value.to_string()])).collect()
}

// The far end of a report call that refuses the request instead of answering it.
struct Refusing;

#[async_trait::async_trait]
impl s3lite_kernel::domain::kernel::roundtrip::RoundTripper for Refusing {
    async fn round_trip_streaming(&self, _: http::Request<s3lite_kernel::domain::kernel::roundtrip::ReqBody>) -> anyhow::Result<http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody>> {
        Err(anyhow!("the endpoint refused the report call"))
    }
}

#[path = "batch_object_tests/retention_lock_tests.rs"]
mod retention_lock_tests;
#[path = "batch_object_tests/job_pull_tests.rs"]
mod job_pull_tests;

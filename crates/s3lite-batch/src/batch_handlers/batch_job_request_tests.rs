//! What a batch job says about itself before it is ever run: its kind, the report it will write, and the copy that leaves the server.
#![warn(unused_must_use)]
use super::*;
use crate::batch_handlers::REDACTED_TEXT;

fn replicate_job() -> BatchJobRequest {
    let mut job = BatchJobRequest { id: "job-1".to_string(), user: "alice".to_string(), ..Default::default() };
    let mut replicate = BatchJobReplicateV1::default();
    replicate.api_version = "v1".to_string();
    replicate.source.bucket = "origin".to_string();
    replicate.source.creds.access_key = "AKIAORIGIN".to_string();
    replicate.source.creds.secret_key = "secret-of-the-origin".to_string();
    replicate.source.creds.session_token = "token-of-the-origin".to_string();
    replicate.target.bucket = "archive".to_string();
    replicate.target.creds.access_key = "AKIAARCHIVE".to_string();
    replicate.target.creds.secret_key = "secret-of-the-archive".to_string();
    replicate.flags.notify.endpoint = "https://example.invalid/notify".to_string();
    replicate.flags.notify.token = "Bearer notify-secret".to_string();
    job.replicate = Some(replicate);
    job
}

// The same job as a document in the meta volume: what the server writes, reads back and removes.
use crate::batch_expire::MAX_BATCH_RULES;
use crate::batch_objects_tests::BatchObjects;
use crate::BatchJobExpireFilter;

const JOB_RECORD: &str = "batch-jobs/clean-logs";

fn expire_job() -> BatchJobRequest {
    let mut job = BatchJobRequest { id: "clean-logs".to_string(), user: "alice".to_string(), ..Default::default() };
    let mut expire = BatchJobExpire::default();
    expire.api_version = "v1".to_string();
    expire.bucket = "logs".to_string();
    job.expire = Some(expire);
    job
}

fn store_that_knows(bucket: &str) -> BatchObjects {
    let store = BatchObjects::default();
    store.buckets.lock().unwrap().insert(bucket.to_string());
    store
}

#[path = "batch_job_request_tests/job_kind_tests.rs"]
mod job_kind_tests;
#[path = "batch_job_request_tests/job_bucket_tests.rs"]
mod job_bucket_tests;

//! What a replication job definition accepts before it runs, what a push asks permission for, and what the job reports
//! to the notification endpoint it was given.
#![warn(unused_must_use)]

use super::*;
use crate::batch_handlers::constants::BATCH_REPL_JOB_API_VERSION;
use crate::internal::auth;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{BatchActor, UserIdentity, is_batch_job_authz_error, new_batch_job_submitter_with};
use crate::batch_objects_tests::BatchObjects;
use crate::tests::{Remote, Reply};
use crate::{
    AppState, BatchJobInfo, BatchJobKV, BatchJobReplicateCredentials, BatchJobReplicateResourceType,
    BatchJobReplicateSource, BatchJobReplicateTarget, BatchJobRequest, BatchJobSnowball,
    BATCH_JOB_REPLICATE_RESOURCE_S3,
};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;

// The snowball options a submitted job carries: the admin API fills them before the job is validated.
fn snowball() -> BatchJobSnowball {
    BatchJobSnowball { disable: Some(false), batch: Some(100), in_memory: Some(true), compress: Some(false), smaller_than: Some("5MiB".to_string()), skip_errs: Some(true), ..Default::default() }
}

fn creds(access_key: &str) -> BatchJobReplicateCredentials {
    BatchJobReplicateCredentials { access_key: access_key.to_string(), secret_key: "secret-of-the-far-end".to_string(), ..Default::default() }
}

// A push: a bucket of this cluster to a remote target. Both sides are s3.lite clusters.
fn push_job() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { type_: batch_job_replicate_resource_remote(), bucket: "photos".to_string(), snowball: snowball(), ..Default::default() },
        target: BatchJobReplicateTarget { type_: batch_job_replicate_resource_remote(), bucket: "archive".to_string(), endpoint: "http://target.example.com".to_string(), creds: creds("AKIATARGETKEY"), ..Default::default() },
        ..Default::default()
    }
}

// The far end, saying that its bucket is versioned.
fn far_end() -> Arc<Remote> {
    let far = Remote::new();
    far.answer("GET", "versioning", Reply::xml("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"));
    far
}

// The far end, saying that its bucket keeps no versions.
fn far_end_unversioned() -> Arc<Remote> {
    let far = Remote::new();
    far.answer("GET", "versioning", Reply::xml("<VersioningConfiguration></VersioningConfiguration>"));
    far
}

// The drives of this cluster: both buckets of the job are there, so a refusal is about the job and not about a bucket.
fn store() -> Arc<BatchObjects> {
    let api = BatchObjects::default();
    api.buckets.lock().unwrap().extend(["photos".to_string(), "archive".to_string()]);
    Arc::new(api)
}

async fn refused(job: &mut BatchJobReplicateV1) -> anyhow::Error {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far);
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.err().expect("the job definition is refused")
}

fn metadata(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

// A pull: the source is a bucket of a remote cluster, the target is a bucket of this one.
fn pull_job() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { type_: batch_job_replicate_resource_remote(), bucket: "photos".to_string(), endpoint: "http://source.example.com".to_string(), path: "on".to_string(), creds: creds("AKSOURCEKEY"), snowball: snowball(), ..Default::default() },
        target: BatchJobReplicateTarget { type_: batch_job_replicate_resource_remote(), bucket: "archive".to_string(), ..Default::default() },
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// What a copy needs before it copies: a remote end it can reach and a submitter it can name.
// ---------------------------------------------------------------------------

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

#[path = "batch_job_replicate_v1_impls_tests/job_remote_tests.rs"]
mod job_remote_tests;
#[path = "batch_job_replicate_v1_impls_tests/job_endpoint_tests.rs"]
mod job_endpoint_tests;

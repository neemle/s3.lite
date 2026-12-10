//! The run of a key rotation job: the walk it makes, what it hands to a worker, and how it settles the job.
#![warn(unused_must_use)]

use super::*;
use crate::batch_objects_tests::BatchObjects;
use crate::batch_rotate::batch_job_key_rotate_flags::BatchJobKeyRotateFlags;
use crate::batch_rotate::rotate_launch::RotateLaunch;
use crate::BatchJobKV;
use crate::internal::auth;
use crate::internal::bucket::versioning;
use crate::internal::http as xhttp;
use crate::internal::kms;
use crate::pkg::policy;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{
    AuthCtx, BatchCounts, BatchJobInfo, BatchJobInfoRef, BatchJobNotification, BatchJobRequest,
    BatchJobRetry, ObjectInfo, ObjectLocked, SealRequest, UserIdentity, batch_unavailable,
    is_batch_job_unavailable, is_err_bucket_not_found,
    new_batch_job_submitter_with, new_encrypt_reader,
};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::BucketVersioningQueries;
use std::collections::HashMap;
use std::time::Instant;

/// The versioning system of the buckets: the run only asks it what a bucket is.
struct Versioning(versioning::Versioning);
s3lite_service_core::impl_hub_any!(Versioning);

#[async_trait::async_trait]
impl BucketVersioningQueries for Versioning {
    async fn enabled(&self, _: &str) -> bool { self.0.enabled() }
    async fn prefix_enabled(&self, _: &str, prefix: &str) -> bool { self.0.prefix_enabled(prefix) }
    async fn suspended(&self, _: &str) -> bool { self.0.suspended() }
    async fn prefix_suspended(&self, _: &str, prefix: &str) -> bool { self.0.prefix_suspended(prefix) }
    async fn get_value(&self, _: &str) -> anyhow::Result<versioning::Versioning> { Ok(self.0.clone()) }
}

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

// The policy of the submitter: it may read a version and write it back.
fn allow_rotation() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:PutObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document")
}

fn allowed() -> TestBatchPolicies {
    TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() }
}

// A process state that can seal a key: the builtin KMS, IAM that answers for the submitter,
// and a bucket layer that says what the bucket of the job is.
fn app_with(policies: TestBatchPolicies) -> &'static AppState {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(policies));
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("batch-key", &[7u8; 32]).expect("a builtin KMS key")));
    app
}

/// A key rotation job over `photos/pics/`, with the retry the test asks for.
fn rotation_job(retry: BatchJobRetry) -> BatchJobRequest {
    BatchJobRequest {
        id: "rotate-1".to_string(),
        key_rotate: Some(BatchJobKeyRotateV1 {
            bucket: "photos".to_string(),
            prefix: "pics/".to_string(),
            flags: BatchJobKeyRotateFlags { retry, ..Default::default() },
            ..Default::default()
        }),
        ..Default::default()
    }
}

struct Harness {
    app: &'static AppState,
    store: Arc<BatchObjects>,
    job: BatchJobRequest,
}

fn harness(policies: TestBatchPolicies, retry: BatchJobRetry) -> Harness {
    let app = app_with(policies);
    let mut job = rotation_job(retry);
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records its credential")));
    Harness { app, store: Arc::new(BatchObjects::default()), job }
}

/// The store holding one version of `pics/a.jpg` sealed by this server, and the item its walk gives back.
async fn sealed_version(h: &Harness, kind: &'static dyn crypto::Type, key_id: &str) -> ObjectInfo {
    let body = b"rotate me";
    let mut metadata = HashMap::new();
    let ctx = Ctx::background();
    let content = Box::new(std::io::Cursor::new(body.to_vec()));
    let request = SealRequest { kind: Some(kind), key_id, key: &[], bucket: "photos", object: "pics/a.jpg", crypto_ctx: kms::Context::default() };
    new_encrypt_reader(h.app.host_ports(), &ctx.to_token(), content, request, &mut metadata).await.expect("the server seals a key for the object");
    let stored = ObjectInfo { name: "pics/a.jpg".to_string(), version_id: "v-1".to_string(), size: body.len() as i64, actual_size: Some(body.len() as i64), user_defined: metadata, ..Default::default() };
    h.store.versions.lock().unwrap().insert("pics/a.jpg".to_string(), stored.clone());
    h.store.documents.lock().unwrap().insert("pics/a.jpg".to_string(), body.to_vec());
    ObjectInfo { name: "pics/a.jpg".to_string(), version_id: "v-1".to_string(), user_defined: stored.user_defined, ..Default::default() }
}

struct Run {
    run: Arc<RotateRun>,
    store: Arc<BatchObjects>,
    info: BatchJobInfoRef,
}

async fn start(h: &Harness, listed: Vec<ObjectInfo>, cursor: &str) -> Run {
    *h.store.listed.lock().unwrap() = listed;
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: h.job.id.clone(), job_type: h.job.type_().to_string(), object: cursor.to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let rotate = h.job.key_rotate.as_ref().expect("a key rotation job").clone();
    let run = Arc::new(RotateRun::new(&rotate, RotateLaunch { ctx: &ctx, api: h.store.clone(), job: h.job.clone(), app: h.app, info: info.clone() }).expect("a run of a key rotation job"));
    Run { run, store: h.store.clone(), info }
}

// The worker count of a run is read from the server environment once per process, so a server configured with a
// broken count is exercised in a child of the test binary.
const BROKEN_CHILD: &str = "S3LITE_BATCH_KEYROTATION_BROKEN_WORKERS_UNIT_CHILD";
const BROKEN_TEST: &str = "batch_rotate::rotate_run::rotate_run_tests::a_run_of_a_server_configured_with_a_broken_worker_count_does_not_start";

// The run of the harness without the expect of `start`: a worker count the server refuses is the outcome under test.
fn try_start(h: &Harness, cursor: &str) -> std::result::Result<RotateRun, Error> {
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: h.job.id.clone(), job_type: h.job.type_().to_string(), object: cursor.to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let rotate = h.job.key_rotate.as_ref().expect("a key rotation job").clone();
    RotateRun::new(&rotate, RotateLaunch { ctx: &ctx, api: h.store.clone(), job: h.job.clone(), app: h.app, info: info.clone() })
}

const ZERO_CHILD: &str = "S3LITE_BATCH_KEYROTATION_ZERO_WORKERS_UNIT_CHILD";
const ZERO_TEST: &str = "batch_rotate::rotate_run::rotate_run_tests::a_run_of_a_server_configured_without_rotation_workers_does_not_start";

#[tokio::test]
async fn a_run_of_a_server_configured_with_a_broken_worker_count_does_not_start() {
    if std::env::var_os(BROKEN_CHILD).is_some() {
        let h = harness(allowed(), BatchJobRetry::default());
        let _ = start(&h, Vec::new(), "").await;
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", BROKEN_TEST, "--nocapture"])
        .env(BROKEN_CHILD, "1")
        .env("_S3LITE_BATCH_KEYROTATION_WORKERS", "many")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "a run cannot be built with \"many\" workers: {stdout}");
    assert!(stderr.contains("invalid digit found in string"), "the server says the worker count it was given is not a number: {stderr}");
}

#[tokio::test]
async fn a_run_of_a_server_configured_without_rotation_workers_does_not_start() {
    if std::env::var_os(ZERO_CHILD).is_some() {
        let h = harness(allowed(), BatchJobRetry::default());
        let error = match try_start(&h, "") {
            Ok(_) => panic!("the server cannot build the workers of a run configured with no workers"),
            Err(error) => error,
        };
        assert_eq!(error.to_string(), "n must be > 0", "the server says the worker count it was configured with is not usable");
        assert!(h.store.walks.lock().unwrap().is_empty(), "a run that could not start walked nothing");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", ZERO_TEST, "--nocapture"])
        .env(ZERO_CHILD, "1")
        .env("_S3LITE_BATCH_KEYROTATION_WORKERS", "0")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success() && stdout.contains("1 passed"), "the child should have seen the refused worker count: {stdout}\n{stderr}");
}

#[path = "rotate_run_tests/version_job_tests.rs"]
mod version_job_tests;
#[path = "rotate_run_tests/failure_walk_tests.rs"]
mod failure_walk_tests;

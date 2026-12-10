//! The run of an expire job: the walk it makes, the batches its rules build, and how it settles the state of the job.
#![warn(unused_must_use)]
use super::*;
use crate::batch_expire::batch_job_expire_filter::BatchJobExpireFilter;
use crate::batch_expire::batch_job_expire_purge::BatchJobExpirePurge;
use crate::batch_expire::constants::{BATCH_JOB_EXPIRE_DELETED, BATCH_JOB_EXPIRE_OBJECT, EXPIRE_BATCH_SIZE};
use crate::batch_expire::expire_batcher::ExpireBatcher;
use crate::ItemOrErr;
use s3lite_time::Timestamp;
use crate::batch_expire::walk_end::WalkEnd;
use crate::batch_objects_tests::BatchObjects;
use crate::{BatchJobInfo, BatchJobInfoRef, BatchJobPrefix, BatchJobRetry, ObjectInfo, batch_unavailable};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::BucketVersioningQueries;
use crate::is_err_bucket_not_found;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::BatchJobNotification;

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

fn app() -> &'static AppState {
    let app = Box::leak(Box::new(AppState::new()));
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    app
}

fn rule(kind: &str, retain: i64) -> BatchJobExpireFilter {
    BatchJobExpireFilter { type_: kind.to_string(), purge: BatchJobExpirePurge { retain_versions: retain, ..Default::default() }, ..Default::default() }
}

/// A job of one expire definition over `photos`, with the retry the test asks for.
fn expire_job(expire: BatchJobExpire) -> BatchJobRequest {
    BatchJobRequest { id: "job-1".to_string(), expire: Some(expire), ..Default::default() }
}

fn definition(rules: Vec<BatchJobExpireFilter>, prefixes: &[&str]) -> BatchJobExpire {
    BatchJobExpire { bucket: "photos".to_string(), prefix: BatchJobPrefix(prefixes.iter().map(|prefix| prefix.to_string()).collect()), rules, retry: BatchJobRetry { attempts: 1, delay: 1_000_000, ..Default::default() }, ..Default::default() }
}

/// One version of the walk: a key, whether it is the latest, and its age.
fn version(name: &str, latest: bool, marker: bool) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: format!("v-{name}"), is_latest: latest, delete_marker: marker, mod_time: Timestamp::from_secs_nanos(1_500_000_000, 0), num_versions: 3, ..Default::default() }
}

struct Run {
    run: Arc<ExpireRun>,
    store: Arc<BatchObjects>,
    info: BatchJobInfoRef,
}

/// A run over the given listing, with the cursor an earlier run may have left.
async fn run_over(rules: Vec<BatchJobExpireFilter>, prefixes: &[&str], listed: Vec<ObjectInfo>, cursor: &str) -> Run {
    let ctx = Ctx::background();
    run_under(&ctx, rules, prefixes, listed, cursor).await
}

/// A run started inside `parent`: the context the server handed to the job, which the run inherits.
async fn run_under(parent: &Ctx, rules: Vec<BatchJobExpireFilter>, prefixes: &[&str], listed: Vec<ObjectInfo>, cursor: &str) -> Run {
    let job = expire_job(definition(rules, prefixes));
    let store = Arc::new(BatchObjects::default());
    *store.listed.lock().unwrap() = listed;
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), object: cursor.to_string(), ..Default::default() });
    let run = Arc::new(ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: parent, api: store.clone(), job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job"));
    Run { run, store, info }
}

/// The batches the batcher makes of `listed`, and how its walk ended.
async fn batches_of(run: &ExpireRun, listed: Vec<ObjectInfo>) -> (Vec<Vec<ExpireObjInfo>>, WalkEnd) {
    let (results_tx, results) = mpsc::channel(listed.len().max(1));
    for item in listed {
        results_tx.send(ItemOrErr { item, err: None }).await.expect("the batcher reads the listing");
    }
    drop(results_tx);
    let (batches_tx, mut batches_rx) = mpsc::channel(8);
    let walk_end = ExpireBatcher::new(run, batches_tx).collect(results, &run.ctx.child()).await;
    let mut batches = Vec::new();
    while let Some(batch) = batches_rx.recv().await {
        batches.push(batch);
    }
    (batches, walk_end)
}

// --- the versions and keys one run expires: what a delete answers, and what a purge of a whole key leaves counted ---

use crate::internal::auth;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{UserIdentity, new_batch_job_submitter_with};

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

// A process state whose IAM knows the account that submitted the job, so a worker can act as that submitter.
fn authorized_app() -> &'static AppState {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies::default()));
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    app
}

/// A run whose job records who submitted it, with the retry its definition asks for.
async fn authorized_over(rules: Vec<BatchJobExpireFilter>, prefixes: &[&str], listed: Vec<ObjectInfo>, cursor: &str, retry: BatchJobRetry) -> Run {
    let mut expire = definition(rules, prefixes);
    expire.retry = retry;
    let mut job = expire_job(expire);
    let app = authorized_app();
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records the credential that submitted it")));
    let store = Arc::new(BatchObjects::default());
    *store.listed.lock().unwrap() = listed;
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), object: cursor.to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let run = Arc::new(ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store.clone(), job: &job, app, info: info.clone() }).await.expect("a run of an expire job"));
    Run { run, store, info }
}

/// A run over one key whose deletes answer `answers` in order; the last answer repeats once they are used up.
async fn run_answering(answers: &[&str]) -> Run {
    let run = authorized_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 1)], &[], vec![version("a.jpg", true, false)], "", retries(3)).await;
    *run.store.delete_answers.lock().unwrap() = answers.iter().map(|answer| answer.to_string()).collect();
    run
}

fn retries(attempts: i64) -> BatchJobRetry {
    BatchJobRetry { attempts, delay: 1_000, ..Default::default() }
}

/// One entry of a batch: the version the walk matched over `photos`, and whether the rule purges the whole key.
fn entry(name: &str, version_id: &str, expire_all: bool) -> ExpireObjInfo {
    ExpireObjInfo { object_info: ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), bucket: "photos".to_string(), mod_time: Timestamp::from_secs_nanos(1_500_000_000, 0), num_versions: 3, ..Default::default() }, expire_all, ..Default::default() }
}

/// A run whose job reports to `endpoint`; its walk lists nothing.
async fn run_reporting_to(endpoint: &str) -> Run {
    let mut expire = definition(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[]);
    expire.notification_cfg = BatchJobNotification { endpoint: endpoint.to_string(), ..Default::default() };
    let job = expire_job(expire);
    let store = Arc::new(BatchObjects::default());
    let info = BatchJobInfoRef::new(BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() });
    let ctx = Ctx::background();
    let run = Arc::new(ExpireRun::new(job.expire.as_ref().expect("an expire job"), ExpireLaunch { ctx: &ctx, api: store.clone(), job: &job, app: app(), info: info.clone() }).await.expect("a run of an expire job"));
    Run { run, store, info }
}

// The worker count of a run is read from the server environment once per process, so a broken value is exercised in a child.
const WORKERS_CHILD: &str = "S3LITE_BATCH_EXPIRE_WORKERS_UNIT_CHILD";
const WORKERS_TEST: &str = "batch_expire::expire_run::expire_run_tests::a_run_of_a_server_configured_with_a_broken_worker_count_does_not_start";

#[tokio::test]
async fn a_run_of_a_server_configured_with_a_broken_worker_count_does_not_start() {
    if std::env::var_os(WORKERS_CHILD).is_some() {
        let Run { .. } = run_over(vec![rule(BATCH_JOB_EXPIRE_OBJECT, 0)], &[], Vec::new(), "").await;
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", WORKERS_TEST, "--nocapture"])
        .env(WORKERS_CHILD, "1")
        .env("_S3LITE_BATCH_EXPIRATION_WORKERS", "many")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "a run cannot be built with \"many\" workers: {stdout}");
    assert!(stderr.contains("invalid digit found in string"), "the server says the worker count it was given is not a number: {stderr}");
}

#[path = "expire_run_tests/job_key_tests.rs"]
mod job_key_tests;
#[path = "expire_run_tests/version_key_tests.rs"]
mod version_key_tests;
#[path = "expire_run_tests/purge_stopped_tests.rs"]
mod purge_stopped_tests;

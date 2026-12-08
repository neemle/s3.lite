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

#[tokio::test]
async fn a_run_takes_the_retry_of_its_job_and_the_cursor_of_an_earlier_run() {
    let h = harness(allowed(), BatchJobRetry { attempts: 2, delay: 5_000_000, ..Default::default() });
    let Run { run, .. } = start(&h, Vec::new(), "pics/b.jpg").await;

    assert_eq!(run.retry_attempts, 2, "the job says how often a version is tried");
    assert_eq!(run.delay_ns, 5_000_000, "and how long to wait between two tries");
    assert_eq!(run.resume_after, "pics/b.jpg", "the run starts after the key an earlier run finished");
}

#[tokio::test]
async fn a_job_that_asks_for_no_retry_takes_the_default_of_the_server() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;

    assert_eq!(run.retry_attempts, BATCH_KEY_ROTATE_JOB_DEFAULT_RETRIES);
    assert_eq!(run.delay_ns, BATCH_KEY_ROTATE_JOB_DEFAULT_RETRY_DELAY);
    assert!(run.resume_after.is_empty(), "a job that never ran walks from the first key");
}

#[tokio::test]
async fn the_walk_of_a_run_covers_the_bucket_and_prefix_of_its_job() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;

    run.clone().execute().await.expect("a walk over an empty prefix ends without an error");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), "pics/".to_string())], "the walk is asked for the prefix of the job");
    assert!(info.read().complete && !info.read().failed, "a run that walked to the end of the bucket is done");
    let path = info.read().get_job_report_path().expect("a key rotation job writes a rotation report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "the state of the job was saved in the meta volume");
}

#[tokio::test]
async fn a_walk_that_cannot_start_pauses_the_job_and_hands_the_outage_back() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    *store.walk_error.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("a meta volume that is down stops the run");

    assert!(is_batch_job_unavailable(&error), "an outage keeps its kind for whoever starts the job again: {error}");
    assert_eq!(info.read().paused_reason, "object listing unavailable: the walk of the meta volume failed");
    assert!(!info.read().failed && !info.read().complete, "a paused job is neither done nor failed");
}

#[tokio::test]
async fn a_walk_of_a_bucket_that_is_not_there_ends_the_run_with_that_error() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    *store.walk_missing_bucket.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("the bucket of the job is gone");

    assert!(is_err_bucket_not_found(&error), "a missing bucket is reported as it is, not as an outage: {error}");
    assert!(info.read().paused_reason.is_empty(), "a missing bucket does not pause the job");
}

#[tokio::test]
async fn a_listing_that_fails_midway_becomes_the_cause_of_the_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    *store.walk_item_error.lock().unwrap() = true;

    let error = run.clone().execute().await.expect_err("a walk that fails in the middle stops the run");

    assert!(is_batch_job_unavailable(&error), "the run stops for an outage: {error}");
    assert_eq!(info.read().paused_reason, "object listing unavailable: a drive is down", "the reason the walk gave is kept");
    assert!(!info.read().complete, "the keys after the failure are left to a later run");
}

#[tokio::test]
async fn a_run_that_stops_before_the_end_of_its_walk_leaves_the_rest_to_a_later_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    run.ctx.cancel_with_cause(Some(anyhow!("the worker ran out of memory")));

    let error = run.clone().execute().await.expect_err("a run that stopped early hands its cause back");

    assert_eq!(error.to_string(), "the worker ran out of memory");
    assert!(!info.read().complete && !info.read().failed, "a run that stopped early is neither done nor failed");
    let path = info.read().get_job_report_path().expect("a key rotation job writes a rotation report");
    assert!(store.documents.lock().unwrap().contains_key(&path), "what the run did reach was saved");
}

#[tokio::test]
async fn a_key_at_the_cursor_of_an_earlier_run_is_not_rotated_again() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "pics/a.jpg").await;

    run.clone().execute().await.expect("the run ends");

    assert!(store.infos_read.lock().unwrap().is_empty(), "the key an earlier run finished is not even read");
    assert!(store.copies.lock().unwrap().is_empty(), "and nothing is written for it");
    assert_eq!(info.read().objects, 0);
}

#[tokio::test]
async fn a_version_that_is_not_encrypted_is_left_exactly_as_it_is() {
    let h = harness(allowed(), BatchJobRetry::default());
    let plain = ObjectInfo { name: "pics/plain.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let Run { run, store, info } = start(&h, vec![plain], "").await;

    run.clone().execute().await.expect("the run ends");

    assert!(store.infos_read.lock().unwrap().is_empty(), "a key with no key to rotate is never read");
    assert_eq!(info.read().objects, 0);
    assert!(info.read().complete, "a bucket with nothing to rotate is still a job that finished");
}

#[tokio::test]
async fn a_version_the_walk_lists_is_rotated_and_counted_done() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("the run rotates the version the walk listed");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["pics/a.jpg?v-1".to_string()], "the version is read by the id the walk listed");
    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1, "the version is written back once, in place");
    assert!(crypto::S3.is_encrypted(&copies[0].1.user_defined), "and stays SSE-S3");
    drop(copies);
    assert_eq!(info.read().objects, 1, "the run counted the version it rotated");
    assert_eq!(info.read().object, "pics/a.jpg", "the cursor of the job moved to the key it finished");
    assert!(info.read().complete && !info.read().failed);
}

#[tokio::test]
async fn a_version_sealed_with_sse_kms_is_rotated_with_the_key_of_the_server() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3KMS, "batch-key").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("an SSE-KMS version is rotated too");

    let copies = store.copies.lock().unwrap();
    assert_eq!(copies.len(), 1, "a version sealed by key name is scheduled although it is not SSE-S3");
    assert!(crypto::S3KMS.is_encrypted(&copies[0].1.user_defined), "and stays SSE-KMS");
    drop(copies);
    assert_eq!(info.read().objects, 1);
}

#[tokio::test]
async fn a_version_under_a_legal_hold_is_skipped_and_never_retried() {
    let h = harness(allowed(), BatchJobRetry { attempts: 3, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    {
        let mut versions = h.store.versions.lock().unwrap();
        let stored = versions.get_mut("pics/a.jpg").expect("the version is there");
        stored.user_defined.insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string());
    }
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("a protected version does not end the run");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["pics/a.jpg?v-1".to_string()], "a protected version is tried once, not again");
    assert!(store.copies.lock().unwrap().is_empty(), "and never written");
    assert_eq!(info.read().versions_skipped_locked, 1, "the run counts the version it left in place");
    assert_eq!(info.read().objects_failed, 0, "Object Lock protecting a version is not a failure");
    assert!(info.read().complete);
}

#[tokio::test]
async fn a_version_the_submitter_may_not_touch_refuses_the_job() {
    let h = harness(TestBatchPolicies::default(), BatchJobRetry { attempts: 3, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("the refusal settles the run; it is not an error of the walk");

    assert!(info.read().refused(), "a submitter that cannot rotate ends the job for its owner");
    assert!(info.read().failure_reason.contains("not allowed s3:GetObject"), "the reason of the refusal is recorded: {}", info.read().failure_reason);
    assert!(store.copies.lock().unwrap().is_empty(), "nothing was written for a version the submitter may not touch");
    assert_eq!(info.read().objects, 0, "a refused key is not counted as done");
    assert!(!info.read().complete && info.read().failed, "a refused job did not finish");
}

#[tokio::test]
async fn a_version_that_fails_every_time_is_retried_and_then_counted_failed() {
    let h = harness(allowed(), BatchJobRetry { attempts: 2, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    h.store.bad_copies.lock().unwrap().insert("pics/a.jpg".to_string());
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("a version that cannot be rotated does not end the run");

    assert_eq!(*store.infos_read.lock().unwrap(), vec!["pics/a.jpg?v-1".to_string(); 2], "the version was tried as many times as the job asked for");
    assert_eq!(info.read().objects_failed, 1, "the version that never worked is counted as failed");
    assert_eq!(info.read().object, "pics/a.jpg", "the key that failed is still a key the run passed");
    assert!(!info.read().complete && info.read().failed, "a run with a failed version is not complete");
}

#[tokio::test]
async fn a_run_that_was_refused_schedules_nothing_more_from_its_walk() {
    let h = harness(allowed(), BatchJobRetry::default());
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;
    run.refuse(anyhow!("the credential that submitted the batch job has changed since submission; submit it again"));

    run.clone().execute().await.expect("the refusal already settled the run");

    assert!(store.infos_read.lock().unwrap().is_empty(), "the keys of a refused run are left to a later run");
    assert!(info.read().refused());
}

#[tokio::test]
async fn an_outage_pauses_the_job_instead_of_refusing_it() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, info, .. } = start(&h, Vec::new(), "").await;

    run.refuse(batch_unavailable("IAM is not initialized", Some(anyhow!("the store is not ready"))).expect("an unavailable dependency"));

    assert!(!info.read().refused(), "an outage is not a decision about the job");
    assert_eq!(info.read().paused_reason, "IAM is not initialized: the store is not ready");
    assert!(run.ctx.is_cancelled(), "the workers of a run that stopped for an outage stop at once");
}

#[tokio::test]
async fn a_failure_after_the_run_has_been_told_to_stop_is_left_to_a_later_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;
    run.ctx.cancel_with_cause(Some(anyhow!("a drive went down")));

    let attempt = run.after_failure(anyhow!("the copy of the version failed"));

    assert!(matches!(attempt, RotateAttempt::Abandoned), "a key that was not rotated is tried again by a later run");
}

#[tokio::test]
async fn a_version_left_in_place_by_object_lock_is_not_a_failure() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;

    let attempt = run.after_failure(ObjectLocked { bucket: "photos".to_string(), object: "pics/a.jpg".to_string(), ..Default::default() }.into());

    assert!(matches!(attempt, RotateAttempt::Locked), "a protected version is skipped, not retried");
    assert!(!run.ctx.is_cancelled(), "and the run goes on with the next key");
}

#[tokio::test]
async fn a_worker_waits_for_the_gap_the_config_asks_for_between_versions() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, .. } = start(&h, Vec::new(), "").await;
    run.app.batch.batch_config.write().key_rotation_workers_wait = Duration::from_millis(20);
    let object = ObjectInfo { name: "pics/a.jpg".to_string(), ..Default::default() };

    let started = Instant::now();
    let sequence = run.progress.begin();
    run.record_done(&object, sequence, BatchCounts { objects: 1, ..Default::default() }).await;

    assert!(started.elapsed() >= Duration::from_millis(20), "the next version waits for the gap the config asks for");
    run.progress.finish();
    assert_eq!(run.info.read().object, "pics/a.jpg", "the cursor of the job moved to the key it finished");
    assert_eq!(run.info.read().objects, 1, "and the key was counted when the walk ended");
}

#[tokio::test]
async fn a_state_that_cannot_be_saved_is_logged_and_does_not_end_the_run() {
    let h = harness(allowed(), BatchJobRetry::default());
    let Run { run, store, info } = start(&h, Vec::new(), "").await;
    let path = info.read().get_job_report_path().expect("a key rotation job writes a rotation report");
    store.bad_writes.lock().unwrap().insert(path.clone());
    let object = ObjectInfo { name: "pics/a.jpg".to_string(), ..Default::default() };

    let sequence = run.progress.begin();
    run.record_done(&object, sequence, BatchCounts { objects: 1, ..Default::default() }).await;
    run.persist().await;

    assert!(!run.ctx.is_cancelled(), "a report that cannot be written is logged, it does not stop the run");
    assert!(!store.documents.lock().unwrap().contains_key(&path), "nothing reached the meta volume");
    run.progress.finish();
    assert_eq!(info.read().object, "pics/a.jpg", "the run still counted the key it worked on");
}

#[tokio::test]
async fn a_run_that_cannot_report_to_its_endpoint_still_ends() {
    let mut h = harness(allowed(), BatchJobRetry::default());
    h.job.key_rotate.as_mut().expect("a key rotation job").flags.notify = BatchJobNotification { endpoint: "not a url".to_string(), ..Default::default() };
    let Run { run, info, .. } = start(&h, Vec::new(), "").await;

    run.clone().execute().await.expect("a notification that cannot be sent is logged, not returned");

    assert!(info.read().complete, "the job itself ended; only its notification did not");
}

#[tokio::test]
async fn a_version_the_store_cannot_read_is_a_failure_of_its_key() {
    let h = harness(allowed(), BatchJobRetry { attempts: 1, delay: 1_000, ..Default::default() });
    let listed = sealed_version(&h, &crypto::S3, "").await;
    h.store.bad_infos.lock().unwrap().insert("pics/a.jpg".to_string());
    let Run { run, store, info } = start(&h, vec![listed], "").await;

    run.clone().execute().await.expect("a version that cannot be read does not end the run");

    assert_eq!(info.read().objects_failed, 1, "the key is counted as failed once its tries are used up");
    assert!(store.copies.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_walk_of_a_run_hands_its_workers_only_the_versions_its_filter_selects() {
    let mut h = harness(allowed(), BatchJobRetry::default());
    h.job.key_rotate.as_mut().expect("a key rotation job").flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let listed = sealed_version(&h, &crypto::S3, "").await;
    let Run { run, store, info } = start(&h, vec![listed], "").await;
    *store.walk_applies_filter.lock().unwrap() = true;

    run.clone().execute().await.expect("a run whose filter matches nothing still walks its bucket");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), "pics/".to_string())], "the walk is asked for the prefix of the job");
    assert!(store.copies.lock().unwrap().is_empty(), "a version the filter of the job does not select is never rotated");
    assert!(info.read().complete && !info.read().failed, "a run that selected nothing finishes its walk all the same");
}

// The worker count of a run is read from the server environment once per process, so a server configured with a
// broken count is exercised in a child of the test binary.
const BROKEN_CHILD: &str = "S3LITE_BATCH_KEYROTATION_BROKEN_WORKERS_UNIT_CHILD";
const BROKEN_TEST: &str = "batch_rotate::rotate_run::rotate_run_tests::a_run_of_a_server_configured_with_a_broken_worker_count_does_not_start";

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

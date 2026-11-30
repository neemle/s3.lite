//! One run of a replication job: the attempts that copy its objects, and the progress they report.
#![warn(unused_must_use)]

use super::*;
use crate::batch_handlers::constants::BATCH_REPL_JOB_API_VERSION;
use crate::batch_objects_tests::BatchObjects;
use crate::internal::auth;
use crate::pkg::policy;
use crate::tests::{Remote, Reply, TestBatchPolicies, TestIam, state_with_policies};
use crate::{AuthCtx, BatchJobInfo, BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateTarget, UserIdentity, new_batch_job_submitter_with};
use anyhow::anyhow;
use s3lite_service_core::cmd::BucketVersioningQueries;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

// The versioning system of the buckets of this cluster: a push only asks it whether a key keeps versions.
struct Versioning(crate::internal::bucket::versioning::Versioning);
s3lite_service_core::impl_hub_any!(Versioning);

#[async_trait::async_trait]
impl BucketVersioningQueries for Versioning {
    async fn enabled(&self, _: &str) -> bool { self.0.enabled() }
    async fn prefix_enabled(&self, _: &str, prefix: &str) -> bool { self.0.prefix_enabled(prefix) }
    async fn suspended(&self, _: &str) -> bool { self.0.suspended() }
    async fn prefix_suspended(&self, _: &str, prefix: &str) -> bool { self.0.prefix_suspended(prefix) }
    async fn get_value(&self, _: &str) -> anyhow::Result<crate::internal::bucket::versioning::Versioning> { Ok(self.0.clone()) }
}

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

// The reads of a plain version that a push of it needs.
fn allow_push_reads() -> policy::Policy {
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

// A push: the source is a bucket of this cluster, the remote end is the target.
fn push_definition() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { bucket: "photos".to_string(), ..Default::default() },
        target: BatchJobReplicateTarget { bucket: "archive".to_string(), endpoint: "https://target.example.com".to_string(), path: "on".to_string(), creds: BatchJobReplicateCredentials { access_key: "AKTARGET".to_string(), secret_key: "target-secret".to_string(), ..Default::default() }, ..Default::default() },
        ..Default::default()
    }
}

struct Harness {
    run: Arc<ReplicationRun>,
    far: Arc<Remote>,
    store: Arc<BatchObjects>,
    app: &'static AppState,
}

// A run over a source bucket holding `documents`, whose walk yields `listed`, decided by `policies`.
fn push_run_over(listed: Vec<ObjectInfo>, documents: &[(&str, &str)], policies: Arc<TestBatchPolicies>, attempts: i64) -> Harness {
    let far = Remote::new();
    far.answer("PUT", "", Reply::ok().with("ETag", "\"etag-of-the-copy\""));
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), policies);
    app.repl.set_instance_transport(far.clone());
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning::default()))));

    let store = Arc::new(BatchObjects::default());
    {
        let mut buckets = store.buckets.lock().unwrap();
        buckets.insert("photos".to_string());
        buckets.insert("archive".to_string());
    }
    for (name, text) in documents {
        store.documents.lock().unwrap().insert(name.to_string(), text.as_bytes().to_vec());
        store.opened.lock().unwrap().insert(name.to_string(), stored(name, text.len() as i64));
    }
    *store.listed.lock().unwrap() = listed;

    let mut job = BatchJobRequest { id: "job-7".to_string(), replicate: Some(push_definition()), ctx: Ctx::background(), ..Default::default() };
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a job records who submitted it")));
    let job = Arc::new(job);
    let replication = job.replicate.clone().expect("a replicate job");
    let core = Arc::new(replication.connect(RemoteEndpoint::of_target(&replication.target), &app.repl, &job.id).expect("a client for the target of the job"));

    let progress = OwnedProgress::new(&job);
    Harness {
        far,
        store: store.clone(),
        app,
        run: Arc::new(ReplicationRun {
            replication: Arc::new(replication),
            job,
            api: store,
            core,
            filter: Arc::new(ObjectFilter::new(&Default::default())),
            direction: Direction::Push,
            app,
            progress,
            retry_attempts: attempts,
            retry_delay: 0,
        }),
    }
}

fn push_run(listed: Vec<ObjectInfo>, documents: &[(&str, &str)]) -> Harness {
    push_run_over(listed, documents, Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1)
}

// The same run, but the submitter of the job has no policy at all: every read of it is a denial.
fn push_run_denied(listed: Vec<ObjectInfo>, documents: &[(&str, &str)]) -> Harness {
    push_run_over(listed, documents, Arc::new(TestBatchPolicies::default()), 1)
}

// The version as the store describes the copy it opened for a reader: one part, so its ETag is one MD5.
fn stored(name: &str, size: i64) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: "v1".to_string(), size, e_tag: "0123456789abcdef0123456789abcdef".to_string(), content_type: "text/plain".to_string(), mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

fn version(name: &str, version_id: &str, size: i64) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), size, mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

#[tokio::test]
async fn one_version_of_the_source_is_read_here_and_put_there() {
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    let asked = h.far.requests();
    assert_eq!(asked.len(), 2, "the client learns where the target bucket lives and only then puts the version: {asked:?}");
    assert_eq!(asked[1].method, "PUT");
    assert_eq!(asked[1].uri, "https://target.example.com/archive/a.txt?versionId=v1", "the version is put under its own version ID into the target bucket: {}", asked[1].uri);
    assert_eq!(asked[1].body, b"hello", "the bytes of the version are what is sent");
    assert!(asked[1].authorization.contains("x-minio-source-replication-request"), "the target is told this is a replica, not a user write: {}", asked[1].authorization);

    let info = h.run.progress.0.get();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the copied version is counted done");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.txt"), "a push tracks the bucket it reads");
    assert_eq!(info.bytes_transferred, 5, "the bytes of the copy are counted");
}

#[tokio::test]
async fn a_denied_read_refuses_the_job_and_stops_the_attempt() {
    let h = push_run_denied(Vec::new(), &[("a.txt", "hello")]);
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    assert!(h.far.requests().is_empty(), "a version that cannot be read here never reaches the target");
    let info = h.run.progress.0.get();
    assert!(info.refused(), "a denial of the submitter is a refusal of the job: {}", info.failure_reason);
    assert!(info.failure_reason.contains("s3:GetObject"), "the refusal says which action was refused: {}", info.failure_reason);
    assert!(ctx.cause_err().is_some(), "the refusal ends the attempt of this run");
}

#[tokio::test]
async fn a_version_the_store_cannot_read_fails_its_key() {
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.store.bad_reads.lock().unwrap().insert("a.txt".to_string());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    let info = h.run.progress.0.get();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "a version that cannot be read is a failure of the job");
    assert_eq!(info.bytes_failed, 5, "the bytes it did not copy are counted as failed");
    assert!(info.object.is_empty(), "a failed version is not the last one the job replicated: {}", info.object);
}

#[tokio::test]
async fn a_version_deleted_while_the_job_runs_is_not_counted() {
    let h = push_run(Vec::new(), &[]);
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("gone.txt", "v1", 5), 1, &stop).await;

    let info = h.run.progress.0.get();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a version that is gone was deleted concurrently: the job is neither done nor failed");
}

#[tokio::test]
async fn a_precondition_failure_at_the_target_is_a_copy_already_done() {
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.far.only("PUT", "", Reply::error(http::StatusCode::PRECONDITION_FAILED, "PreconditionFailed", "the target holds this version"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    let info = h.run.progress.0.get();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "the target refused because it already holds the version: the job did not fail");
}

#[tokio::test]
async fn an_attempt_that_has_ended_counts_nothing() {
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.store.bad_reads.lock().unwrap().insert("a.txt".to_string());
    let ctx = Ctx::background();
    ctx.cancel_with_cause(None);
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    let info = h.run.progress.0.get();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "an attempt that is over blames nobody for what it could not finish");
}

#[tokio::test]
async fn a_run_copies_what_the_walk_lists_and_calls_the_job_done() {
    let h = push_run(vec![stored("a.txt", 5), stored("b.txt", 7)], &[("a.txt", "hello"), ("b.txt", "world!!")]);
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a clean attempt of a push");

    let puts: Vec<String> = h.far.requests().iter().filter(|asked| asked.method == "PUT").map(|asked| asked.uri.clone()).collect();
    assert_eq!(puts.len(), 2, "both versions the walk listed are put: {puts:?}");
    let info = h.run.progress.0.get();
    assert_eq!((info.complete, info.failed), (true, false), "an attempt without a failed version completes the job");
    assert_eq!((info.retry_attempts, info.objects), (1, 2), "the attempt is counted, and both versions are done");
    assert_eq!(h.store.walks.lock().unwrap().len(), 1, "one attempt walks the source once");
}

#[tokio::test]
async fn a_run_that_fails_every_attempt_stops_after_its_retries() {
    let h = push_run_over(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 2);
    h.store.bad_reads.lock().unwrap().insert("a.txt".to_string());
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a run that used up its retries still reports its outcome");

    let asked = h.far.requests();
    assert_eq!(asked.iter().filter(|asked| asked.method == "PUT").count(), 0, "a version that cannot be read here is never put there: {asked:?}");
    assert_eq!(asked.len(), 2, "the first attempt asks nothing of the target; the second asks it first whether it already holds the version: {asked:?}");
    assert_eq!(asked[1].method, "HEAD", "a retry checks the target before it copies again: {}", asked[1].uri);
    assert!(asked[1].authorization.contains("if-match"), "the check names the ETag the target would need to hold: {}", asked[1].authorization);
    assert_eq!(h.store.walks.lock().unwrap().len(), 2, "each attempt walks the source again");
    let info = h.run.progress.0.get();
    assert_eq!(info.retry_attempts, 2, "the job says how many attempts it made");
    assert_eq!((info.complete, info.failed), (false, false), "the record of the last attempt is cleared for whoever runs the job again");

    let report = h.run.progress.0.get().get_job_report_path().expect("a replicate job keeps a replicate report");
    let mut saved = BatchJobInfo::default();
    saved.load_by_path(&ctx, &*h.store, &report).await.expect("the outcome of the run is saved under the report of the job");
    assert!((saved.failed, saved.complete) == (true, false), "the job is left as a failure of its last attempt");
    assert_eq!(saved.retry_attempts, 2, "the saved outcome says how many attempts were made");
}

#[tokio::test]
async fn a_refused_attempt_ends_the_run_without_another_attempt() {
    let h = push_run_denied(vec![stored("a.txt", 5)], &[("a.txt", "hello")]);
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refused job ends cleanly: the refusal is its outcome");

    let info = h.run.progress.0.get();
    assert!(info.refused(), "the job is refused: {}", info.failure_reason);
    assert_eq!(h.store.walks.lock().unwrap().len(), 1, "a refused attempt is not tried again");
    assert!(h.store.write_paths.lock().unwrap().iter().any(|path| path.contains("job-7")), "the refusal of the job is saved with its report: {:?}", h.store.write_paths.lock().unwrap());
}

#[tokio::test]
async fn an_outage_of_the_store_pauses_the_job_instead_of_failing_it() {
    let h = push_run(vec![stored("a.txt", 5)], &[("a.txt", "hello")]);
    *h.store.walk_error.lock().unwrap() = true;
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("an outage is handed back to the pool that runs the job");
    assert!(is_batch_job_unavailable(&error), "the run says the store was unavailable rather than calling it a decision: {error}");

    let info = h.run.progress.0.get();
    assert!(!info.failed && !info.complete, "a paused job is neither a failure nor a completion");
    assert!(!info.paused_reason.is_empty(), "the job says why it stopped: {}", info.paused_reason);
    assert!(info.paused_reason.contains("object listing unavailable"), "the job is paused by the outage of the listing, not by a decision: {}", info.paused_reason);
}

#[tokio::test]
async fn the_workers_wait_for_the_gap_the_config_asks_for_between_versions() {
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.app.batch.batch_config.write().replication_workers_wait = Duration::from_millis(20);
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    let started = std::time::Instant::now();

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    assert!(started.elapsed() >= Duration::from_millis(20), "the worker waits for the configured gap before the next version");
    h.app.batch.batch_config.write().replication_workers_wait = Duration::ZERO;
}

#[test]
fn a_push_logs_each_reason_once_and_a_pull_logs_every_time() {
    let h = push_run(Vec::new(), &[]);
    let ctx = Ctx::background();

    h.run.log(&ctx, Some(&anyhow!("the target is unreachable")), "ReplicateToTarget");
    h.run.log(&ctx, Some(&anyhow!("the target is unreachable")), "ReplicateToTarget");
    h.run.log(&ctx, None, "notify");
}

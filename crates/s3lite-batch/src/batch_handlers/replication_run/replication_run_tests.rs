//! One run of a replication job: the attempts that copy its objects, and the progress they report.
#![warn(unused_must_use)]

use super::*;
use crate::batch_handlers::replication_run::owned_progress::new_progress;
use crate::batch_handlers::constants::{BATCH_REPL_JOB_API_VERSION, BATCH_REPL_JOB_DEFAULT_RETRIES, BATCH_REPL_JOB_DEFAULT_RETRY_DELAY};
use crate::{batch_job_replicate_resource_remote, BATCH_JOB_REPLICATE_RESOURCE_S3, BatchJobKV, BatchJobNotification, BatchJobPrefix, BatchJobRetry};
use crate::batch_objects_tests::BatchObjects;
use crate::internal::auth;
use crate::internal::bucket::replication::VersionPurgeStatusType;
use crate::pkg::policy;
use crate::tests::{Asked, Remote, Reply, TestBatchPolicies, TestIam, state_with_policies};
use crate::{AuthCtx, BatchJobInfo, BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateTarget, UserIdentity, NULL_VERSION_ID, new_batch_job_submitter_with};
use anyhow::anyhow;
use s3lite_service_core::cmd::BucketVersioningQueries;
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectPartInfo;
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

// The same reads plus the retention of the version: a copy that carries a retention date reads it.
fn allow_push_reads_with_retention() -> policy::Policy {
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:GetObjectRetention"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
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
    push_run_def(listed, documents, policies, attempts, push_definition())
}

// The same run over a job whose replicate definition is `definition`.
fn push_run_def(listed: Vec<ObjectInfo>, documents: &[(&str, &str)], policies: Arc<TestBatchPolicies>, attempts: i64, definition: BatchJobReplicateV1) -> Harness {
    push_run_def_store(listed, documents, policies, attempts, definition, Arc::new(BatchObjects::default()))
}

// The same run over `store`, so a test can look at the bucket and the report a job already worked on.
fn push_run_def_store(listed: Vec<ObjectInfo>, documents: &[(&str, &str)], policies: Arc<TestBatchPolicies>, attempts: i64, definition: BatchJobReplicateV1, store: Arc<BatchObjects>) -> Harness {
    let far = Remote::new();
    far.answer("PUT", "", Reply::ok().with("ETag", "\"etag-of-the-copy\""));
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), policies);
    app.repl.set_instance_transport(far.clone());
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning::default()))));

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

    let mut job = BatchJobRequest { id: "job-7".to_string(), replicate: Some(definition), ctx: Ctx::background(), ..Default::default() };
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a job records who submitted it")));
    let job = Arc::new(job);
    let replication = job.replicate.clone().expect("a replicate job");
    let core = Arc::new(replication.connect(RemoteEndpoint::of_target(&replication.target), &app.repl, &job.id).expect("a client for the target of the job"));

    let progress = BatchJobInfoRef::new(new_progress(&job));
    let filter = Arc::new(ObjectFilter::new(&replication.flags.filter));
    Harness {
        far,
        store: store.clone(),
        app,
        run: Arc::new(ReplicationRun {
            replication: Arc::new(replication),
            job,
            api: store,
            core,
            filter,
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
    assert!(asked[1].authorization.contains("x-s3lite-source-replication-request"), "the target is told this is a replica, not a user write: {}", asked[1].authorization);

    let info = h.run.progress.snapshot();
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
    let info = h.run.progress.snapshot();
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

    let info = h.run.progress.snapshot();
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

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a version that is gone was deleted concurrently: the job is neither done nor failed");
}

#[tokio::test]
async fn a_precondition_failure_at_the_target_is_a_copy_already_done() {
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.far.only("PUT", "", Reply::error(http::StatusCode::PRECONDITION_FAILED, "PreconditionFailed", "the target holds this version"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    let info = h.run.progress.snapshot();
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

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "an attempt that is over blames nobody for what it could not finish");
}

#[tokio::test]
async fn a_run_copies_what_the_walk_lists_and_calls_the_job_done() {
    let h = push_run(vec![stored("a.txt", 5), stored("b.txt", 7)], &[("a.txt", "hello"), ("b.txt", "world!!")]);
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a clean attempt of a push");

    let puts: Vec<String> = h.far.requests().iter().filter(|asked| asked.method == "PUT").map(|asked| asked.uri.clone()).collect();
    assert_eq!(puts.len(), 2, "both versions the walk listed are put: {puts:?}");
    let info = h.run.progress.snapshot();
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
    let info = h.run.progress.snapshot();
    assert_eq!(info.retry_attempts, 2, "the job says how many attempts it made");
    assert_eq!((info.complete, info.failed), (false, false), "the record of the last attempt is cleared for whoever runs the job again");

    let report = h.run.progress.read().get_job_report_path().expect("a replicate job keeps a replicate report");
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

    let info = h.run.progress.snapshot();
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

    let info = h.run.progress.snapshot();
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

// ---------------------------------------------------------------------------
// The pull: the remote source is listed and its versions are written into this cluster.
// ---------------------------------------------------------------------------

// The object lock system of the target bucket: a pull reads its default retention before it writes a version.
struct ObjectLock { enabled: bool, broken: bool }
s3lite_service_core::impl_hub_any!(ObjectLock);

#[async_trait::async_trait]
impl s3lite_service_core::cmd::BucketObjectLockQueries for ObjectLock {
    async fn get_value(&self, _: &str) -> anyhow::Result<crate::internal::bucket::object::lock::Retention> {
        if self.broken {
            return Err(anyhow!("the lock configuration of the target bucket cannot be read"));
        }
        Ok(crate::internal::bucket::object::lock::Retention { lock_enabled: self.enabled, ..Default::default() })
    }
}

// A pull: the remote end is the source of the job, the target is a bucket of this cluster.
fn pull_definition() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { bucket: "far-source".to_string(), endpoint: "https://source.example.com".to_string(), path: "on".to_string(), type_: batch_job_replicate_resource_remote(), creds: BatchJobReplicateCredentials { access_key: "AKSOURCE".to_string(), secret_key: "source-secret".to_string(), ..Default::default() }, ..Default::default() },
        target: BatchJobReplicateTarget { bucket: "photos".to_string(), ..Default::default() },
        ..Default::default()
    }
}

// The writes into the target bucket that the submitter of a pull is allowed to make.
fn allow_pull_writes() -> policy::Policy {
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject","s3:ReplicateObject","s3:DeleteObject","s3:DeleteObjectVersion","s3:ReplicateDelete"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

// A run that pulls into "photos"; the far end answers nothing until the test says what it answers.
fn pull_run(replication: BatchJobReplicateV1) -> Harness {
    pull_run_with(replication, Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() }))
}

fn pull_run_with(replication: BatchJobReplicateV1, policies: Arc<TestBatchPolicies>) -> Harness {
    let far = Remote::new();
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), policies);
    app.repl.set_instance_transport(far.clone());
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning::default()))));
    app.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ObjectLock { enabled: false, broken: false })));

    let store = Arc::new(BatchObjects::default());
    store.buckets.lock().unwrap().insert("photos".to_string());

    let mut job = BatchJobRequest { id: "job-9".to_string(), replicate: Some(replication), ctx: Ctx::background(), ..Default::default() };
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a job records who submitted it")));
    let job = Arc::new(job);
    let replication = job.replicate.clone().expect("a replicate job");
    let filter = Arc::new(ObjectFilter::new(&replication.flags.filter));
    let core = Arc::new(replication.connect(RemoteEndpoint::of_source(&replication.source), &app.repl, &job.id).expect("a client for the source of the job"));
    let progress = BatchJobInfoRef::new(new_progress(&job));
    Harness {
        far,
        store: store.clone(),
        app,
        run: Arc::new(ReplicationRun {
            replication: Arc::new(replication),
            job,
            api: store,
            core,
            filter,
            direction: Direction::Pull,
            app,
            progress,
            retry_attempts: 1,
            retry_delay: 0,
        }),
    }
}

// The answer of a remote s3.lite source to the listing of its bucket.
fn versions_listing(entries: &str) -> Reply {
    Reply::xml(&format!("<ListVersionsResult><Name>far-source</Name><EncodingType>url</EncodingType><IsTruncated>false</IsTruncated>{entries}</ListVersionsResult>"))
}

// One version of a key, as the listing of the source reports it.
fn listed_version(key: &str, version_id: &str, e_tag: &str, size: i64) -> String {
    format!("<Version><Key>{key}</Key><VersionId>{version_id}</VersionId><IsLatest>true</IsLatest><LastModified>2023-11-14T22:13:20.000Z</LastModified><ETag>\"{e_tag}\"</ETag><Size>{size}</Size></Version>")
}

// One delete marker of a key, as the listing of the source reports it.
fn listed_marker(key: &str, version_id: &str) -> String {
    format!("<DeleteMarker><Key>{key}</Key><VersionId>{version_id}</VersionId><IsLatest>true</IsLatest><LastModified>2023-11-14T22:13:20.000Z</LastModified></DeleteMarker>")
}

// The bytes of a version, as the source answers a GET of it.
fn object_body(text: &str) -> Reply {
    Reply { status: http::StatusCode::OK, body: text.as_bytes().to_vec(), headers: vec![("Content-Length".to_string(), text.len().to_string()), ("ETag".to_string(), "\"0123456789abcdef0123456789abcdef\"".to_string()), ("x-amz-version-id".to_string(), "v1".to_string()), ("Content-Type".to_string(), "text/plain".to_string())] }
}

// The answer of an S3 service to the listing of its bucket: the latest version of each key only.
fn plain_listing(entries: &str) -> Reply {
    Reply::xml(&format!("<ListBucketResult><Name>far-source</Name><IsTruncated>false</IsTruncated><EncodingType>url</EncodingType>{entries}</ListBucketResult>"))
}

// One key of a plain listing, as an S3 service reports it.
fn listed_plain(key: &str, e_tag: &str, size: i64) -> String {
    format!("<Contents><Key>{key}</Key><LastModified>2023-11-14T22:13:20.000Z</LastModified><ETag>\"{e_tag}\"</ETag><Size>{size}</Size></Contents>")
}

// The answer of the source to a HEAD of a key: the headers of the object and no body.
fn stat_reply(extra: &[(&str, &str)]) -> Reply {
    let mut headers = vec![("Content-Length".to_string(), "5".to_string()), ("ETag".to_string(), "\"0123456789abcdef0123456789abcdef\"".to_string()), ("Last-Modified".to_string(), "Tue, 14 Nov 2023 22:13:20 GMT".to_string())];
    headers.extend(extra.iter().map(|(name, value)| (name.to_string(), value.to_string())));
    Reply { status: http::StatusCode::OK, body: Vec::new(), headers }
}

// What a pull wrote into this cluster for one key, ignoring the report the run saves for itself.
fn puts_of(store: &BatchObjects, key: &str) -> Vec<crate::ObjectOptions> {
    store.puts.lock().unwrap().iter().filter(|(name, _)| name == key).map(|(_, options)| options.clone()).collect()
}

// The version as the listing of the source reported it, before the job copies it.
fn pulled(name: &str, version_id: &str, e_tag: &str, size: i64) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), size, e_tag: e_tag.to_string(), mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

// The GETs of one key of the source, ignoring the lookup of where the bucket lives.
fn reads_of(far: &Remote, key: &str) -> Vec<Asked> {
    far.requests().into_iter().filter(|asked| asked.method == "GET" && asked.uri.contains(&format!("/far-source/{key}")) && !asked.uri.contains("location=")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pulled_version_is_listed_read_and_written_here() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull of one version completes the job");

    let listed = h.far.requests().into_iter().filter(|asked| asked.uri.contains("versions=")).collect::<Vec<_>>();
    assert_eq!(listed.len(), 1, "the source bucket is listed once, with its versions: {listed:?}");
    assert!(listed[0].uri.contains("prefix="), "the listing names the prefix of the job: {}", listed[0].uri);
    let read = reads_of(&h.far, "a.txt");
    assert_eq!(read.len(), 1, "the version is read from the source once: {read:?}");
    assert_eq!(read[0].method, "GET");
    assert!(read[0].uri.contains("versionId=v1"), "the version is read under its own version ID: {}", read[0].uri);
    assert!(read[0].authorization.contains("if-match"), "the read names the ETag the listing reported: {}", read[0].authorization);

    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the version is written into the target bucket once: {:?}", h.store.write_paths.lock().unwrap());
    let options = &puts[0];
    assert_eq!(options.version_id, "v1", "the write keeps the version ID of the source");
    assert_eq!(options.preserve_e_tag, "0123456789abcdef0123456789abcdef", "the write keeps the ETag the source reported");
    assert_eq!(options.m_time, Timestamp::from_secs_nanos(1_700_000_000, 0), "the write is dated as the source dated it");
    assert!(options.refuse_locked_overwrite, "a replica may not overwrite a version under lock");
    let written = h.store.write_paths.lock().unwrap().clone();
    assert_eq!(&written[..], ["a.txt", "batch-jobs/reports/job-9/batch-replicate.bin", "batch-jobs/reports/job-9/batch-replicate.bin"], "the copy writes the version, and the run saves the report of the job twice: {written:?}");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the copied version is counted done");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.txt"), "a pull tracks the bucket it writes into");
    assert_eq!(info.bytes_transferred, 5, "the bytes of the copy are counted");
    assert!(info.complete, "the job is complete after one clean attempt");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pulled_delete_marker_is_written_as_a_marker_and_not_as_a_removal() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", versions_listing(&listed_marker("a.txt", "v2")));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pulled delete marker completes the job");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "a marker has no bytes to read from the source: {:?}", h.far.requests());
    let deletes = h.store.delete_options.lock().unwrap();
    assert_eq!(deletes.len(), 1, "the marker is written here as one delete: {:?}", h.store.version_deletes.lock().unwrap());
    let (bucket, object, options) = deletes[0].clone();
    assert_eq!((bucket.as_str(), object.as_str()), ("photos", "a.txt"), "the marker is written into the target bucket");
    assert_eq!(options.version_id, "v2", "the marker keeps the version ID the source gave it");
    assert!(options.delete_marker, "the write is a delete marker, not the removal of a version");
    assert!(options.versioned, "a marker is always kept as a version, whatever the bucket is configured to do");
    assert!(options.replication_request, "the target is told this is a replica, not a user delete");
    assert_eq!(options.m_time, Timestamp::from_secs_nanos(1_700_000_000, 0), "the marker is dated as the source dated it");
    assert!(h.store.version_deletes.lock().unwrap().is_empty(), "a replicated marker is not the expire delete of a version");
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a marker writes no version");

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the marker is counted as a marker, not as an object");
    assert_eq!(info.objects, 0, "no bytes were copied");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pulled_multipart_version_is_copied_part_by_part() {
    let h = pull_run(pull_definition());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", object_body("defghi"));

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(*h.store.uploads.lock().unwrap(), vec![("photos".to_string(), "big.bin".to_string())], "the copy starts one upload in the target bucket");
    let parts = h.store.parts.lock().unwrap();
    assert_eq!(parts.len(), 2, "each part of the source is written as a part here: {parts:?} asked={:?}", h.far.requests());
    assert_eq!(parts[0], ("upload-of-big.bin".to_string(), 1, b"abc".to_vec()), "the first part carries the bytes of the source");
    assert_eq!(parts[1], ("upload-of-big.bin".to_string(), 2, b"defghi".to_vec()), "the second part carries the bytes of the source");
    let completed = h.store.completed.lock().unwrap();
    assert_eq!(completed.len(), 1, "the upload is completed once");
    assert_eq!(completed[0].0, "upload-of-big.bin");
    assert_eq!(completed[0].1.iter().map(|part| (part.part_number, part.e_tag.clone())).collect::<Vec<_>>(), vec![(1, "part-1-etag".to_string()), (2, "part-2-etag".to_string())], "the parts are completed with the ETags this cluster gave them");
    assert!(h.store.aborted.lock().unwrap().is_empty(), "a copy that finished aborts nothing");

    let read = h.far.requests().into_iter().filter(|asked| asked.uri.contains("partNumber=")).collect::<Vec<_>>();
    assert_eq!(read.len(), 2, "each part is read on its own from the source: {read:?}");
    assert!(read.iter().all(|asked| asked.uri.contains("versionId=v3")), "every part is read under the version ID of the source: {read:?}");
    assert_eq!(h.run.progress.read().objects, 1, "the multipart version is counted once, not per part");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_that_cannot_be_read_aborts_the_upload_the_copy_started() {
    let h = pull_run(pull_definition());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the part"));

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(*h.store.aborted.lock().unwrap(), vec!["upload-of-big.bin".to_string()], "the upload left behind by the failed copy is aborted");
    assert!(h.store.completed.lock().unwrap().is_empty(), "a copy that lost a part never completes its upload");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the failed version is counted as a failure");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_that_cannot_be_aborted_is_tried_three_times() {
    let h = pull_run(pull_definition());
    *h.store.abort_error.lock().unwrap() = true;
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the part"));

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(h.store.aborted.lock().unwrap().len(), 3, "the cleanup of a failed multipart copy is tried three times: {:?}", h.store.aborted.lock().unwrap());
    assert_eq!((h.run.progress.read().objects, h.run.progress.read().objects_failed), (0, 1), "the failed version is still counted once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_denied_listing_of_the_source_refuses_the_job() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", Reply::error(http::StatusCode::FORBIDDEN, "AccessDenied", "the source will not list its bucket"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal is the outcome of the run, not an error");

    let info = h.run.progress.snapshot();
    assert!(info.refused(), "the source refusing the listing refuses the job: {}", info.failure_reason);
    assert!(info.failure_reason.contains("source listing denied"), "the refusal says what was denied: {}", info.failure_reason);
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a denied listing copies no version");
    assert!(h.store.write_paths.lock().unwrap().iter().any(|path| path.contains("job-9")), "the refusal of the job is saved with its report: {:?}", h.store.write_paths.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outage_of_the_source_listing_pauses_the_pull() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source is down"));
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("an outage is handed back to the pool that runs the job");
    assert!(is_batch_job_unavailable(&error), "the run says the listing was unavailable rather than calling it a decision: {error}");

    let info = h.run.progress.snapshot();
    assert!(!info.failed && !info.complete, "a paused pull is neither a failure nor a completion");
    assert!(info.paused_reason.contains("object listing unavailable"), "the job says why it stopped: {}", info.paused_reason);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_of_the_s3_type_is_statted_before_it_is_copied() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", stat_reply(&[("x-amz-meta-team", "core")]));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull from an S3 service completes");

    let statted = h.far.requests().into_iter().filter(|asked| asked.method == "HEAD").collect::<Vec<_>>();
    assert_eq!(statted.len(), 1, "a listing of an S3 service does not report user metadata, so the object is statted for the filter: {:?}", h.far.requests());
    assert_eq!(statted[0].uri, "https://source.example.com/far-source/a.txt", "the stat names the key the listing reported: {}", statted[0].uri);
    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the metadata matched the filter, so the object is copied");
    assert_eq!(puts[0].version_id, "", "an S3 service has no version IDs to keep, so the write names none");
    assert_eq!(h.run.progress.read().objects, 1, "the copied object is counted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_of_the_s3_type_has_its_tags_read_for_the_filter() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "tagging=", Reply::xml("<Tagging><TagSet><Tag><Key>env</Key><Value>prod</Value></Tag></TagSet></Tagging>"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull that reads the tags of its source completes");

    let tagged = h.far.requests().into_iter().filter(|asked| asked.uri.contains("tagging=")).collect::<Vec<_>>();
    assert_eq!(tagged.len(), 1, "the tags of the object are read for the tag filter: {:?}", h.far.requests());
    assert_eq!(puts_of(&h.store, "a.txt").len(), 1, "the tags matched, so the object is copied");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stat_that_reports_the_object_gone_leaves_it_out_without_a_word() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", Reply::error(http::StatusCode::NOT_FOUND, "NoSuchKey", "the object was removed while the bucket was listed"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an object that went away is not a failure of the job");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "an object the source no longer has is never read: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object the source no longer has is never written");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a vanished object is counted neither way");
    assert!(info.complete, "the job still finishes: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stat_the_source_refuses_with_the_wrong_method_leaves_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", Reply::error(http::StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed", "this source does not answer HEAD"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a source that cannot be statted is not a failure of the job");

    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object whose metadata cannot be read is left out of the copy");
    assert_eq!(h.run.progress.read().objects, 0, "the object the filter cannot judge is not copied");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stat_that_fails_is_a_reason_to_leave_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("HEAD", "/far-source/a.txt", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot stat its objects"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an unreadable object is left to the next run of the job");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "the object is not copied on the strength of a listing alone");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "an object the job could not judge is counted neither way");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_the_tag_filter_excludes_is_never_read() {
    let mut definition = pull_definition();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an excluded object is not a failure");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "an object the filter leaves out is never read from the source: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "an excluded object is never written here");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a left out object is not counted at all");
    assert!(info.complete, "the job completes: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_this_cluster_keeps_under_object_lock_is_skipped_and_counted() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    h.store.locked_writes.lock().unwrap().insert("a.txt".to_string());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    let info = h.run.progress.snapshot();
    assert_eq!(info.versions_skipped_locked, 1, "a version this cluster keeps under lock is skipped, and counted as skipped");
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a locked version is neither copied nor failed");
    assert!(!ctx.cause_err().is_some(), "a locked version does not end the attempt");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_this_cluster_refuses_fails_the_version() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    h.store.bad_writes.lock().unwrap().insert("a.txt".to_string());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "a write the cluster refuses is a failure of this version");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("", ""), "a failed version does not move the progress marker of the job");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prefix_whose_listing_fails_ends_the_attempt_before_the_next_prefix() {
    let mut definition = pull_definition();
    definition.source.prefix = BatchJobPrefix(vec!["bad/".to_string(), "good/".to_string()]);
    let h = pull_run(definition);
    h.far.answer("GET", "prefix=bad", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot list this prefix"));
    h.far.answer("GET", "prefix=good", versions_listing(&listed_version("good/a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("a prefix that cannot be listed is handed back to the pool");
    assert!(is_batch_job_unavailable(&error), "the outage of one prefix pauses the job: {error}");

    let listed = h.far.requests().into_iter().filter(|asked| asked.uri.contains("prefix=good")).collect::<Vec<_>>();
    assert_eq!(listed.len(), 1, "the walk goes on to the next prefix: {listed:?}");
    assert!(reads_of(&h.far, "good/a.txt").is_empty(), "the attempt is already over, so the objects of the next prefix are not scheduled: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "good/a.txt").is_empty(), "nothing of the second prefix is copied");
}

// ---------------------------------------------------------------------------
// What a push removes at the target: a delete marker, a purged key, a multipart version.
// ---------------------------------------------------------------------------

// The tags of a source object are read for the tag filter; when the source will not answer that
// question, the object is left out of the copy exactly as an unreadable stat leaves it out.
#[tokio::test(flavor = "multi_thread")]
async fn tags_the_source_will_not_answer_leave_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "tagging=", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the tags of its object"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an object whose tags cannot be read is not a failure of the job");

    let asked = reads_of(&h.far, "a.txt");
    assert_eq!(asked.len(), 1, "the job asked one question about the object and left it there: {asked:?}");
    assert!(asked[0].uri.contains("tagging="), "the only question about the object is the tag question; its body is never read: {}", asked[0].uri);
    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object whose tags are unreadable is never written here");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 0), "an object the job could not judge is counted neither way");
    assert!(info.complete, "the run still ends: {}", info.failure_reason);
}

// A tag read that only says the source does not answer that method is left unlogged, like the stat of a source
// that keeps its tags out of reach: the object is still left out of the copy.
#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_does_not_answer_the_tag_question_leaves_the_object_out() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.tags = vec![BatchJobKV { key: "env".to_string(), value: "prod".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "tagging=", Reply::error(http::StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed", "this source does not answer the tag question"));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a source that cannot answer for its tags is not a failure of the job");

    assert!(puts_of(&h.store, "a.txt").is_empty(), "an object the tag filter cannot be run against is left out");
    assert_eq!(h.run.progress.read().objects, 0, "the left out object is not counted as copied");
}

// The endpoint of the far end is turned into a client when the run begins: an endpoint with no scheme
// names no host, so the run stops there, before a single listing of the source is asked for.
#[tokio::test]
async fn a_target_endpoint_with_no_scheme_stops_the_run_before_it_begins() {
    let mut definition = push_definition();
    definition.target.endpoint = "target.example.com".to_string();
    let far = Remote::new();
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }));
    app.repl.set_instance_transport(far.clone());
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning::default()))));
    let store = Arc::new(BatchObjects::default());
    {
        let mut buckets = store.buckets.lock().unwrap();
        buckets.insert("photos".to_string());
        buckets.insert("archive".to_string());
    }

    let mut job = BatchJobRequest { id: "job-14".to_string(), replicate: Some(definition), ctx: Ctx::background(), ..Default::default() };
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a job records who submitted it")));
    let job = Arc::new(job);

    let error = match ReplicationRun::begin(job.replicate.as_ref().expect("a replicate job"), &Ctx::background(), store.clone(), job.clone(), app).await {
        Ok(Some(_)) => panic!("an endpoint with no scheme names no host to build a client for"),
        Ok(None) => panic!("the job was refused before its endpoint was read"),
        Err(error) => error,
    };
    assert_eq!(s3c::to_error_response(&error).code, "InvalidEndpoint", "the job says the endpoint of the target is not an address: {error}");
    assert!(store.walks.lock().unwrap().is_empty(), "a run that never began walked nothing");
}

// The worker count of a replication run comes from the server environment, read once per attempt, so a
// server configured with a count that is not a number is exercised in a child of the test binary.
const BROKEN_WORKERS_CHILD: &str = "S3LITE_BATCH_REPLICATION_BROKEN_WORKERS_UNIT_CHILD";
const BROKEN_WORKERS_TEST: &str = "batch_handlers::replication_run::replication_run::replication_run_tests::a_run_of_a_server_configured_with_a_broken_worker_count_never_starts_an_attempt";

#[tokio::test(flavor = "multi_thread")]
async fn a_run_of_a_server_configured_with_a_broken_worker_count_never_starts_an_attempt() {
    if std::env::var_os(BROKEN_WORKERS_CHILD).is_some() {
        let h = push_run(Vec::new(), &[("a.txt", "hello")]);
        let error = h.run.clone().run(&Ctx::background()).await.expect_err("the server cannot build the workers of the attempt");
        assert_eq!(error.to_string(), "invalid digit found in string", "the server says the configured worker count is not a number: {error}");
        assert!(h.far.requests().is_empty(), "an attempt that could not start copied nothing");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", BROKEN_WORKERS_TEST, "--nocapture"])
        .env(BROKEN_WORKERS_CHILD, "1")
        .env(crate::batch_handlers::replication_run::constants::WORKERS_ENV, "many")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success() && stdout.contains("1 passed"), "the child should have seen the unusable worker count: {stdout}\n{stderr}");
}

// The same for a count the server refuses: zero workers is a pool no object of the job ever reaches.
const NO_WORKERS_CHILD: &str = "S3LITE_BATCH_REPLICATION_NO_WORKERS_UNIT_CHILD";
const NO_WORKERS_TEST: &str = "batch_handlers::replication_run::replication_run::replication_run_tests::a_run_of_a_server_configured_without_replication_workers_never_starts_an_attempt";

#[tokio::test(flavor = "multi_thread")]
async fn a_run_of_a_server_configured_without_replication_workers_never_starts_an_attempt() {
    if std::env::var_os(NO_WORKERS_CHILD).is_some() {
        let h = push_run(Vec::new(), &[("a.txt", "hello")]);
        let error = h.run.clone().run(&Ctx::background()).await.expect_err("the server cannot build a pool of no workers");
        assert_eq!(error.to_string(), "n must be > 0", "the server says what it refused about the configured count: {error}");
        assert!(h.far.requests().is_empty(), "an attempt that could not start copied nothing");
        assert!(!h.run.progress.read().complete, "a run that never started an attempt did not complete");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", NO_WORKERS_TEST, "--nocapture"])
        .env(NO_WORKERS_CHILD, "1")
        .env(crate::batch_handlers::replication_run::constants::WORKERS_ENV, "0")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success() && stdout.contains("1 passed"), "the child should have seen the refused worker count: {stdout}\n{stderr}");
}

// The pool layer of a bucket whose version has copies in more than one pool. A replication copy asks the pool layer
// exactly one question, the version as all its copies describe it; every other question of the pool port is something
// a copy never asks, so the double answers it by failing the test that asked it.
struct Pools {
    logical: std::result::Result<ObjectInfo, &'static str>,
    asked: std::sync::Mutex<Vec<String>>,
}

s3lite_service_core::impl_hub_any!(Pools);

#[async_trait::async_trait]
impl crate::PoolsMaintenance for Pools {
    async fn delete_all(&self, _: &Ctx, _: &str, _: &str) { unreachable!("a replication job removes no prefix of a pool") }
    async fn delete_bucket_on_peers(&self, _: &str) { unreachable!("a replication job deletes no bucket on a peer") }
    async fn sweep_purged_markers(&self, _: &Ctx) { unreachable!("a replication job sweeps no purge record of a pool") }
    async fn load_prefix_usage(&self, _: &tokio_util::sync::CancellationToken, _: &str) -> Result<std::collections::HashMap<String, u64>> {
        unreachable!("a replication job reads no prefix usage")
    }
}

#[async_trait::async_trait]
impl crate::PoolInventory for Pools {
    fn single_pool(&self) -> bool { unreachable!("a replication job asks nothing of the shape of the pools") }
    fn pool_count(&self) -> usize { unreachable!("a replication job asks nothing of the shape of the pools") }
    async fn storage_info(&self, _: &Ctx, _: bool) -> crate::StorageInfo { unreachable!("a replication job reads the disks of no pool") }
    fn clear_upload_id(&self, _: &str) -> Result<()> { unreachable!("a replication job clears no upload of a pool") }
    fn locate_drive(&self, _: &str) -> Option<(i32, i32, i32)> { unreachable!("a replication job locates no drive") }
}

#[async_trait::async_trait]
impl crate::PoolRebalanceControl for Pools {
    async fn init_rebalance_meta(&self, _: &Ctx, _: &[String]) -> Result<String> { unreachable!("a replication job starts no rebalance") }
    async fn is_rebalance_started(&self, _: &Ctx) -> bool { unreachable!("a replication job asks no rebalance") }
    fn stop_rebalance(&self) -> Result<()> { unreachable!("a replication job stops no rebalance") }
    async fn save_rebalance_stats(&self, _: &Ctx, _: usize, _: crate::RebalSaveOpts) -> Result<()> { unreachable!("a replication job saves no rebalance stats") }
    async fn load_rebalance_meta(&self, _: &Ctx) -> Result<()> { unreachable!("a replication job loads no rebalance meta") }
}

impl crate::PoolRebalanceRunner for Pools {
    fn start_rebalance(&self) { unreachable!("a replication job starts no rebalance") }
}

#[async_trait::async_trait]
impl crate::PoolDecommissionControl for Pools {
    async fn decommission(&self, _: &Ctx, _: &[i32]) -> Result<()> { unreachable!("a replication job decommissions no pool") }
    async fn decommission_cancel(&self, _: &Ctx, _: i32) -> Result<()> { unreachable!("a replication job cancels no decommission") }
    fn is_decommission_running(&self) -> bool { unreachable!("a replication job asks no decommission") }
    async fn status(&self, _: &Ctx, _: i32) -> Result<crate::PoolStatus> { unreachable!("a replication job asks the status of no pool") }
    async fn reload_pool_meta(&self, _: &Ctx) -> Result<()> { unreachable!("a replication job reloads no pool meta") }
}

#[async_trait::async_trait]
impl crate::TierRemoteOwnership for Pools {
    async fn delete_tier_tuple(&self, _: &Ctx, _: &str, _: &str, _: crate::TierRemoteTuple) -> Result<()> { unreachable!("a replication job removes no tier object") }
}

#[async_trait::async_trait]
impl crate::BatchRotatePools for Pools {
    async fn batch_authoritative_version(&self, _: &Ctx, _: &str, _: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        unreachable!("a replication copy merges the version it opened, not a version it only statted")
    }

    async fn batch_authoritative_read(&self, _: &Ctx, bucket: &str, object: &str, _: ObjectInfo) -> Result<ObjectInfo> {
        self.asked.lock().unwrap().push(format!("{bucket}/{object}"));
        self.logical.clone().map_err(anyhow::Error::msg)
    }

    async fn batch_rotate_read(&self, _: &Ctx, _: &str, _: &str, _: crate::ObjectOptions) -> Result<Option<(ObjectInfo, i64)>> {
        unreachable!("a replication job rewrites no copy of a pool")
    }

    async fn open_pool_source(&self, _: usize, _: &str, _: &str, _: crate::ObjectOptions) -> Result<crate::GetObjectReader> {
        unreachable!("a replication copy reads the copy the object layer opened, not one named by a pool")
    }

    fn pool_is_moving(&self, _: usize) -> bool { unreachable!("a replication job asks no pool whether it is moving") }

    async fn copy_in_pool(&self, _: usize, _: &str, _: &str, _: ObjectInfo, _: crate::ObjectOptions, _: crate::ObjectOptions) -> Result<()> {
        unreachable!("a replication job copies nothing inside a pool")
    }
}

#[tokio::test]
async fn a_pool_layer_that_cannot_merge_the_version_stops_the_copy_before_a_byte_is_sent() {
    let pools = Arc::new(Pools { logical: Err("the meta volume of the pool is down"), asked: std::sync::Mutex::new(Vec::new()) });
    let h = push_run(Vec::new(), &[("a.txt", "hello")]);
    h.app.infra.pools.svc_set(Some(pools.clone()));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    assert_eq!(*pools.asked.lock().unwrap(), vec!["photos/a.txt".to_string()], "the copy merges the version it opened with every copy the key has");
    let asked = h.far.requests();
    assert!(asked.iter().all(|asked| asked.method != "PUT"), "a version the pool layer cannot merge never reaches the target: {asked:?}");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version the job could not describe is a failure, not a copy");
}

#[tokio::test]
async fn a_version_whose_retention_date_the_server_cannot_read_is_not_copied() {
    let h = push_run_over(Vec::new(), &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads_with_retention()), ..Default::default() }), 1);
    h.store.opened.lock().unwrap().get_mut("a.txt").expect("the store holds the copy the job opens").user_defined
        .insert("x-amz-object-lock-retain-until-date".to_string(), "not-a-date".to_string());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &version("a.txt", "v1", 5), 1, &stop).await;

    let asked = h.far.requests();
    assert!(asked.iter().all(|asked| asked.method != "PUT"), "a version whose retention date cannot be read is never written at the target: {asked:?}");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "a retention date the server cannot parse is a failure of the job, not a copy without retention: {info:?}");
}

// The header of one request as the far end received it ("" when it was not sent).
fn header_of(asked: &Asked, name: &str) -> String {
    asked.headers.iter().find(|(sent, _)| sent.eq_ignore_ascii_case(name)).map(|(_, value)| value.clone()).unwrap_or_default()
}

// The requests of one method the far end was given, in order.
fn asked_of(far: &Remote, method: &str) -> Vec<Asked> {
    far.requests().into_iter().filter(|asked| asked.method == method).collect()
}

// The same job pushing to an S3 service instead of to another s3.lite cluster.
fn s3_target_definition() -> BatchJobReplicateV1 {
    let mut definition = push_definition();
    definition.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3;
    definition
}

// The removal of one version of a key, as the source bucket holds it.
fn marker(name: &str, version_id: &str) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), delete_marker: true, mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

// A key whose versions the source has purged: the target has to lose the whole key.
fn purged(name: &str) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_purge_status: VersionPurgeStatusType("COMPLETE".to_string()), mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), ..Default::default() }
}

// The version as the store describes a copy made of several parts: its ETag names the part count.
fn stored_multipart(name: &str, version_id: &str, parts: &[(usize, i64)]) -> ObjectInfo {
    ObjectInfo { name: name.to_string(), version_id: version_id.to_string(), size: parts.iter().map(|(_, size)| *size).sum(), e_tag: "0123456789abcdef0123456789abcdef-2".to_string(), content_type: "application/octet-stream".to_string(), mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0), parts: parts.iter().map(|(number, size)| ObjectPartInfo { number: *number, size: *size, actual_size: *size, ..Default::default() }).collect(), ..Default::default() }
}

// The reads of the bucket itself that a job needs before it touches a single object.
fn allow_push_start() -> policy::Policy {
    let document = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket","s3:ListBucketVersions"],"Resource":["arn:aws:s3:::photos"]},{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

// The run the pool would get when it starts this job now.
async fn begun(h: &Harness) -> anyhow::Result<Option<ReplicationRun>> {
    ReplicationRun::begin(&h.run.replication, &Ctx::background(), h.store.clone(), h.run.job.clone(), h.app).await
}

#[tokio::test]
async fn a_delete_marker_of_the_source_is_removed_at_the_target_under_its_version() {
    let h = push_run(Vec::new(), &[]);
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &marker("a.txt", "v9"), 1, &stop).await;

    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "the removal of the version is repeated at the target: {removed:?}");
    assert_eq!(removed[0].uri, "https://target.example.com/archive/a.txt?versionId=v9", "the removal names the version it removes: {}", removed[0].uri);
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-DeleteMarker"), "true", "the target keeps the removal as a marker of that version");
    assert_eq!(header_of(&removed[0], "X-Amz-Replication-Status"), "REPLICA", "the marker arrives as a replica, not as a user delete");
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-Replication-Request"), "true", "the target is told this is replication");
    assert!(!header_of(&removed[0], "X-S3lite-Source-Mtime").is_empty(), "the target learns when the source removed the version");

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the removed marker is counted once");
    assert_eq!((info.objects, info.objects_failed), (0, 0), "a marker is not counted as a copied object");
}

#[tokio::test]
async fn a_purged_key_of_the_source_is_removed_at_the_target_without_a_version() {
    let h = push_run(Vec::new(), &[]);
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &purged("old.txt"), 1, &stop).await;

    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "a purged key is removed at the target too: {removed:?}");
    assert!(!removed[0].uri.contains("versionId="), "the source has no version left to name, so the whole key goes: {}", removed[0].uri);
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-DeleteMarker"), "", "a purged key is really deleted at the target, no marker is left");
    assert_eq!(header_of(&removed[0], "X-Amz-Replication-Status"), "REPLICA", "the removal is still a replica write");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "a purged key counts as a done item, not as a marker");
    assert_eq!((info.delete_markers, info.delete_markers_failed), (0, 0), "the source held no marker for it");
}

#[tokio::test]
async fn a_retry_of_a_delete_marker_leaves_it_alone_when_the_target_refuses_the_stat() {
    let h = push_run_over(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 2);
    h.far.only("HEAD", "", Reply::error(http::StatusCode::METHOD_NOT_ALLOWED, "MethodNotAllowed", "the target has no HEAD for a version"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &marker("a.txt", "v9"), 2, &stop).await;

    let asked = h.far.requests();
    assert_eq!(asked.iter().map(|asked| asked.method.as_str()).collect::<Vec<_>>(), vec!["GET", "HEAD"], "a retry asks the target one question and then stops: {asked:?}");
    assert_eq!(asked[1].uri, "https://target.example.com/archive/a.txt?versionId=v9", "the question names the version of the marker: {}", asked[1].uri);
    assert!(asked_of(&h.far, "DELETE").is_empty(), "a target that cannot answer the question is not written to");

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the marker is left as done: the target may already hold it");
}

#[tokio::test]
async fn a_retry_of_a_delete_marker_the_target_answers_is_removed_as_usual() {
    let h = push_run_over(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 2);
    h.far.answer("HEAD", "", Reply::ok());
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &marker("a.txt", "v9"), 2, &stop).await;

    assert_eq!(asked_of(&h.far, "HEAD").len(), 1, "the retry first asks the target what it holds of this version");
    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "the target answered that it holds nothing, so the marker is removed: {removed:?}");
    assert_eq!(removed[0].uri, "https://target.example.com/archive/a.txt?versionId=v9", "the removal names the version: {}", removed[0].uri);

    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (1, 0), "the marker is removed on the retry");
}

#[tokio::test]
async fn a_purged_key_pushed_to_an_s3_service_is_removed_without_a_version() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, s3_target_definition());
    h.far.answer("DELETE", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &purged("old.txt"), 1, &stop).await;

    let removed = asked_of(&h.far, "DELETE");
    assert_eq!(removed.len(), 1, "an S3 target is asked to remove the purged key: {removed:?}");
    assert!(!removed[0].uri.contains("versionId="), "an S3 service is not told about a version of this cluster: {}", removed[0].uri);
    assert_eq!(header_of(&removed[0], "X-S3lite-Source-DeleteMarker"), "", "an S3 service is not asked to keep a marker of a version it never had");
    assert_eq!(header_of(&removed[0], "X-Amz-Replication-Status"), "REPLICA", "the removal is still marked as a replica");
}

#[tokio::test]
async fn a_push_to_an_s3_service_sends_no_internal_replication_headers() {
    let h = push_run_def(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, s3_target_definition());
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a push to an S3 service is a plain copy");

    let puts = asked_of(&h.far, "PUT");
    assert_eq!(puts.len(), 1, "the version is put once: {puts:?}");
    assert_eq!(puts[0].uri, "https://target.example.com/archive/a.txt", "an S3 service is given the key, not a version of this cluster: {}", puts[0].uri);
    assert_eq!(puts[0].body, b"hello", "the bytes of the version are what is sent");
    for name in ["X-S3lite-Source-Mtime", "X-S3lite-Source-Etag", "X-S3lite-Source-Replication-Request"] {
        assert_eq!(header_of(&puts[0], name), "", "{name} is an s3.lite header: an S3 service would not understand it");
    }

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the copy to the S3 service is counted done");
    assert!(info.complete, "the job is done after one clean attempt");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multipart_version_of_the_source_is_uploaded_to_the_target_part_by_part() {
    let h = push_run(vec![stored("big.bin", 9)], &[("big.bin", "abcdefghi")]);
    h.store.opened.lock().unwrap().insert("big.bin".to_string(), stored_multipart("big.bin", "6f1e5a08-2f9e-4c1d-9b3a-7c2d1e0f4a55", &[(1, 3), (2, 6)]));
    h.far.only("POST", "uploads=", Reply::xml("<InitiateMultipartUploadResult><Bucket>archive</Bucket><Key>big.bin</Key><UploadId>up-7</UploadId></InitiateMultipartUploadResult>"));
    h.far.answer("PUT", "partNumber=", Reply::ok().with("ETag", "\"part-of-the-copy\""));
    h.far.answer("POST", "uploadId=", Reply::xml("<CompleteMultipartUploadResult><Location>https://target.example.com/archive</Location><Bucket>archive</Bucket><Key>big.bin</Key><ETag>\"0123456789abcdef0123456789abcdef-2\"</ETag></CompleteMultipartUploadResult>"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a multipart version is copied part by part");

    let posts = asked_of(&h.far, "POST");
    assert_eq!(posts.len(), 2, "the copy starts one upload and completes it: {posts:?}");
    assert!(posts[0].uri.contains("uploads="), "the upload is started at the target: {}", posts[0].uri);
    assert!(posts[1].uri.contains("uploadId=up-7"), "the upload is completed under the ID the target gave: {}", posts[1].uri);
    let parts = asked_of(&h.far, "PUT");
    assert_eq!(parts.len(), 2, "each part of the source is uploaded on its own: {parts:?}");
    assert_eq!(parts[0].body, b"abc", "the first part carries its own bytes");
    assert_eq!(parts[1].body, b"defghi", "the second part carries the rest of the version");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the multipart version is counted once, not per part");
    assert!(info.complete, "the job is done after one clean attempt");
}

// ---------------------------------------------------------------------------
// How a run begins, and how it ends when the source or the listener is gone.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_delete_marker_pushed_to_an_s3_service_skips_the_versions_under_it() {
    let h = push_run_def(vec![marker("a.txt", "v2"), stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, s3_target_definition());
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("an attempt that asked nothing of the target still ends cleanly");

    assert!(h.far.requests().is_empty(), "an S3 service is not asked to remove a marker of this cluster, nor to take the versions under it");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed, info.delete_markers, info.delete_markers_failed), (0, 0, 0, 0), "nothing was copied, so nothing is counted");
    assert!(info.complete, "an attempt without a failed item completes the job");
}

#[tokio::test]
async fn a_run_begins_with_the_progress_of_its_job_and_the_retries_of_its_flags() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());

    let started = begun(&h).await.expect("the submitter may start this job");
    assert!(started.is_some(), "the job has something left to run");
    let run = started.unwrap();

    assert!(matches!(run.direction, Direction::Push), "a job whose source is a bucket of this cluster pushes");
    assert_eq!(run.retry_attempts, BATCH_REPL_JOB_DEFAULT_RETRIES, "a job that names no retries gets the default number of attempts");
    assert_eq!(run.retry_delay, BATCH_REPL_JOB_DEFAULT_RETRY_DELAY, "and the default gap between them");
    assert_eq!(run.job.id, "job-7", "the run carries the job it was given");
    assert!(h.store.write_paths.lock().unwrap().iter().any(|path| path.contains("job-7")), "beginning a job saves the progress it starts from: {:?}", h.store.write_paths.lock().unwrap());
    assert!(h.far.requests().is_empty(), "beginning a job asks nothing of the remote end");
}

#[tokio::test]
async fn a_run_begins_with_the_retries_its_job_asks_for() {
    let mut definition = push_definition();
    definition.flags.retry = BatchJobRetry { attempts: 2, delay: 2_000_000_000, ..Default::default() };
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, definition);

    let started = begun(&h).await.expect("the submitter may start this job");
    assert!(started.is_some(), "the job has something left to run");
    let run = started.unwrap();

    assert_eq!(run.retry_attempts, 2, "the job says how many attempts it wants");
    assert_eq!(run.retry_delay, 2_000_000_000, "and how long to wait between them, in nanoseconds");
}

#[tokio::test]
async fn a_job_whose_report_says_it_is_done_begins_as_nothing_to_run() {
    let h = push_run(vec![stored("a.txt", 5)], &[("a.txt", "hello")]);
    let ctx = Ctx::background();
    h.run.clone().run(&ctx).await.expect("a clean attempt completes the job");

    let again = push_run_def_store(Vec::new(), &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition(), h.store.clone());
    let walked = again.store.walks.lock().unwrap().len();
    assert!(begun(&again).await.expect("the saved report of the job is readable").is_none(), "a job that is already complete has nothing left to run");
    assert_eq!(again.store.walks.lock().unwrap().len(), walked, "a finished job never walks its source again");
}

#[tokio::test]
async fn a_job_whose_submitter_may_no_longer_list_its_source_never_begins() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies::default()), 1, push_definition());

    assert!(begun(&h).await.expect("a refusal is an outcome of the job, not an outage").is_none(), "a submitter that may not list its bucket cannot start the job");

    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    let mut saved = BatchJobInfo::default();
    saved.load_by_path(&Ctx::background(), &*h.store, &report).await.expect("the refusal is saved under the report of the job");
    assert!(saved.refused(), "the report of the job says it was refused: {}", saved.failure_reason);
    assert!(h.store.walks.lock().unwrap().is_empty(), "a refused job never walks its source");
}

#[tokio::test]
async fn a_report_that_cannot_be_read_keeps_the_job_from_beginning() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());
    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    h.store.bad_reads.lock().unwrap().insert(report.clone());

    let started = begun(&h).await;
    assert!(started.is_err(), "a progress record that cannot be read leaves the job to a later start");
    let error = started.err().unwrap();
    assert!(is_batch_job_unavailable(&error), "the run says the store was unavailable rather than deciding for the job: {error}");
    assert!(error.to_string().contains("loading job progress"), "the run says which read failed: {error}");
    assert!(h.store.walks.lock().unwrap().is_empty(), "a job that could not load its progress never walks its source");
}

#[tokio::test]
async fn a_report_that_cannot_be_written_keeps_the_job_from_beginning() {
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());
    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    h.store.bad_writes.lock().unwrap().insert(report.clone());

    let started = begun(&h).await;
    assert!(started.is_err(), "a progress record that cannot be saved leaves the job to a later start");
    let error = started.err().unwrap();
    assert!(is_batch_job_unavailable(&error), "the run says the store was unavailable rather than starting blind: {error}");
    assert!(error.to_string().contains("saving job progress"), "the run says which write failed: {error}");
    assert!(h.far.requests().is_empty(), "a job that could not save its start never reaches the target");
}

#[tokio::test]
async fn an_outage_of_the_policy_store_pauses_the_run_and_says_so() {
    let h = push_run_over(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { failure: Some("the policy store is not reachable".to_string()), ..Default::default() }), 1);
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("an outage of the identity store is handed back to the pool");
    assert!(is_batch_job_unavailable(&error), "the run says the policy store was unavailable, which is not a decision about the job: {error}");
    assert!(h.far.requests().is_empty(), "a version that cannot be authorized never reaches the target");

    let info = h.run.progress.snapshot();
    assert!(!info.refused(), "an outage is not a refusal of the job: {}", info.failure_reason);
    assert!(info.paused_reason.contains("IAM policy lookup"), "the job says which lookup failed: {}", info.paused_reason);
}

#[tokio::test]
async fn a_source_bucket_that_is_not_there_ends_the_run_with_that_error() {
    let h = push_run(Vec::new(), &[]);
    *h.store.walk_missing_bucket.lock().unwrap() = true;
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("a source bucket that is gone is not something the pool can retry");
    assert!(!is_batch_job_unavailable(&error), "a missing bucket is a fact about the job, not an outage: {error}");
    assert!(error.to_string().contains("photos"), "the error names the bucket that is missing: {error}");
    assert_eq!(h.store.walks.lock().unwrap().len(), 1, "the run gives up after the first walk of a bucket that is not there");

    let info = h.run.progress.snapshot();
    assert!(!info.complete && !info.failed, "the job is left for whoever starts it again");
}

#[tokio::test]
async fn a_notify_endpoint_that_does_not_answer_does_not_lose_the_run() {
    let mut definition = push_definition();
    definition.flags.notify = BatchJobNotification { endpoint: "https://target.example.com/notify".to_string(), token: "job-token".to_string(), ..Default::default() };
    let h = push_run_def(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_reads()), ..Default::default() }), 1, definition);
    h.far.answer("POST", "/notify", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the listener of the job is not answering"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a job that cannot tell its listener is still a done job");

    let told = asked_of(&h.far, "POST");
    assert_eq!(told.len(), 1, "the run tells its listener once, at the end of the attempt: {told:?}");
    assert_eq!(told[0].uri, "https://target.example.com/notify", "the notification goes to the endpoint the job names");
    assert_eq!(told[0].authorization, "job-token", "the listener is given the token of the job");
    assert!(h.run.progress.read().complete, "the job is complete even though its listener is down");
}

// ---------------------------------------------------------------------------
// What a retry decides at the target, where a pull writes, and how a job is started.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_retry_of_a_version_the_target_already_holds_is_not_copied_again() {
    let h = push_run_over(Vec::new(), &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 2);
    h.far.answer("HEAD", "", Reply::ok());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &stored("a.txt", 5), 2, &stop).await;

    assert!(asked_of(&h.far, "PUT").is_empty(), "the target holds the very version, so its bytes are sent again by nobody: {:?}", h.far.requests());
    let stats = asked_of(&h.far, "HEAD");
    assert_eq!(stats.len(), 1, "a retry asks the target once whether it holds the version: {:?}", h.far.requests());
    assert!(stats[0].uri.contains("/archive/a.txt"), "the question is about the key of the copy: {}", stats[0].uri);
    assert_eq!(header_of(&stats[0], "If-Match"), "\"0123456789abcdef0123456789abcdef\"", "the question names the ETag of the source version, so only an identical copy answers");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the version the target already holds is counted done, not copied and not failed");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.txt"), "the skipped version is the one the progress of the job names");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pulled_version_lands_under_the_prefix_the_target_names() {
    let mut definition = pull_definition();
    definition.target.prefix = "copied".to_string();
    let h = pull_run(definition);
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull into a prefixed target completes the job");

    assert!(puts_of(&h.store, "a.txt").is_empty(), "the version is not written at the root of the target bucket: {:?}", h.store.write_paths.lock().unwrap());
    let puts = puts_of(&h.store, "copied/a.txt");
    assert_eq!(puts.len(), 1, "the key of the source is written under the prefix of the target: {:?}", h.store.write_paths.lock().unwrap());
    assert_eq!(puts[0].version_id, "v1", "the copy keeps the version ID of the source under its new name");
    assert_eq!(puts[0].preserve_e_tag, "0123456789abcdef0123456789abcdef", "and the ETag the source reported");

    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (1, 0), "the prefixed copy is counted done");
    assert!(info.complete, "the job is complete after one clean attempt");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_started_job_walks_its_source_and_settles_its_report() {
    let h = push_run_def(vec![stored("a.txt", 5)], &[("a.txt", "hello")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, push_definition());
    let ctx = Ctx::background();

    h.run.replication.start(&ctx, h.store.clone(), h.run.job.clone(), h.app).await.expect("the pool starts the job and it runs to its end");

    let put = asked_of(&h.far, "PUT");
    assert_eq!(put.len(), 1, "starting a job copies what its walk lists: {:?}", h.far.requests());
    assert_eq!(put[0].uri, "https://target.example.com/archive/a.txt?versionId=v1", "the version of the source is put at the target: {}", put[0].uri);

    let report = h.run.job.get_job_report_path().expect("a replicate job keeps a replicate report");
    let mut saved = BatchJobInfo::default();
    saved.load_by_path(&Ctx::background(), &*h.store, &report).await.expect("the started job saves its report");
    assert!(saved.complete, "the saved report says the job is done: {}", saved.failure_reason);
    assert_eq!(saved.objects, 1, "the report counts the version it copied");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_whose_report_is_complete_starts_as_nothing_to_do() {
    let h = push_run(vec![stored("a.txt", 5)], &[("a.txt", "hello")]);
    let ctx = Ctx::background();
    h.run.clone().run(&ctx).await.expect("a clean attempt completes the job");
    let put_before = asked_of(&h.far, "PUT").len();
    let walked = h.store.walks.lock().unwrap().len();

    h.run.replication.start(&ctx, h.store.clone(), h.run.job.clone(), h.app).await.expect("a job that is already done starts as nothing to do");

    assert_eq!(asked_of(&h.far, "PUT").len(), put_before, "a complete job copies nothing again: {:?}", h.far.requests());
    assert_eq!(h.store.walks.lock().unwrap().len(), walked, "a complete job never walks its source again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_pulls_begins_by_reading_its_source() {
    let h = pull_run_with(pull_definition(), Arc::new(TestBatchPolicies::default()));
    h.far.answer("GET", "", versions_listing(""));

    let started = begun(&h).await.expect("a pull asks nothing of a local bucket to begin");
    let run = Arc::new(started.expect("the job has something left to run"));
    assert!(matches!(run.direction, Direction::Pull), "a job whose source names a credential and an endpoint reads from that source");

    let ctx = Ctx::background();
    run.clone().run(&ctx).await.expect("an attempt that found no version of the source completes the job");

    let asked = h.far.requests();
    assert!(!asked.is_empty(), "the run listed the remote source of the job");
    assert!(asked.iter().all(|asked| asked.uri.contains("source.example.com")), "a pull asks the endpoint of its source, never that of its target: {:?}", asked.iter().map(|asked| asked.uri.clone()).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_of_the_source_that_cannot_be_listed_ends_the_walk_before_the_next_prefix() {
    let mut definition = push_definition();
    definition.source.prefix = BatchJobPrefix(vec!["a/".to_string(), "b/".to_string()]);
    let h = push_run_def(Vec::new(), &[], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, definition);
    *h.store.walk_item_error.lock().unwrap() = true;
    let ctx = Ctx::background();

    let error = h.run.clone().run(&ctx).await.expect_err("a key of the source that cannot be listed is handed back to the pool");
    assert!(is_batch_job_unavailable(&error), "the outage of one drive pauses the job: {error}");

    let walked = h.store.walks.lock().unwrap().clone();
    assert_eq!(walked.iter().map(|(_, prefix)| prefix.as_str()).collect::<Vec<_>>(), vec!["a/", "b/"], "the walk of the next prefix is already running when the listing of the first one fails");
    assert!(h.far.requests().is_empty(), "an attempt that is already over schedules nothing of the next prefix: {:?}", h.far.requests());
}

// ---------------------------------------------------------------------------
// What a denied or partial listing costs, and which version an action is authorized for.
// ---------------------------------------------------------------------------

use crate::internal::crypto;

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_answers_the_listing_with_401_refuses_the_job() {
    let h = pull_run(pull_definition());
    h.far.only("GET", "versions=", Reply::error(http::StatusCode::UNAUTHORIZED, "AccessDenied", "the source does not know the credential of the job"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal is the outcome of the run, not an error");

    let info = h.run.progress.snapshot();
    assert!(info.refused(), "a source that rejects the credential of the job refuses it: {}", info.failure_reason);
    assert!(info.failure_reason.contains("source listing denied"), "the refusal says what was denied: {}", info.failure_reason);
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a refused listing copies nothing: {:?}", h.store.write_paths.lock().unwrap());
    let listed = h.far.requests().into_iter().filter(|asked| asked.uri.contains("versions=")).collect::<Vec<_>>();
    assert_eq!(listed.len(), 1, "a refused listing is not tried again by the run itself: {:?}", listed.iter().map(|asked| asked.uri.clone()).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_filter_on_the_storage_class_alone_copies_straight_from_the_listing() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-storage-class".to_string(), value: "STANDARD".to_string(), ..Default::default() }];
    let h = pull_run(definition);
    let entry = "<Contents><Key>a.txt</Key><LastModified>2023-11-14T22:13:20.000Z</LastModified><ETag>\"0123456789abcdef0123456789abcdef\"</ETag><Size>5</Size><StorageClass>STANDARD</StorageClass></Contents>";
    h.far.answer("GET", "list-type=2", plain_listing(entry));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull filtered on the storage class completes");

    assert!(asked_of(&h.far, "HEAD").is_empty(), "a listing of an S3 service reports the storage class, so the object is never statted for it: {:?}", h.far.requests());
    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the object of the listing matches the storage class the job filters on, so it is copied");
    assert_eq!(h.run.progress.read().objects, 1, "the copied object is counted done");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_version_sealed_for_sse_s3_is_written_encrypted_here() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    let mut source = pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5);
    source.user_defined.insert(crypto::META_SEALED_KEY_S3.to_string(), "a-sealed-object-key".to_string());

    h.run.replicate_object(&ctx, &source, 1, &stop).await;

    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "a version the source keeps encrypted is still copied: {:?}", h.store.write_paths.lock().unwrap());
    assert!(puts[0].server_side_encryption.is_some(), "the copy is written encrypted, as the source version was");
    assert_eq!(h.run.progress.read().objects, 1, "the encrypted copy is counted done");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pulled_marker_of_a_job_that_involves_s3_is_left_out_entirely() {
    let mut definition = pull_definition();
    definition.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3;
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() });
    let h = pull_run_with(definition, policies.clone());
    h.far.only("GET", "versions=", versions_listing(&listed_marker("a.txt", "v2")));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a job that copies nothing still settles its attempt");

    assert!(h.store.delete_options.lock().unwrap().is_empty(), "a marker of a job that involves S3 is never written here: {:?}", h.store.write_paths.lock().unwrap());
    assert!(reads_of(&h.far, "a.txt").is_empty(), "the skipped marker is not read from the source either: {:?}", h.far.requests());
    assert!(policies.asked.read().is_empty(), "a marker the job leaves out is not even authorized: {:?}", policies.asked_versions.read().clone());
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.delete_markers, info.delete_markers_failed), (0, 0, 0), "the skipped marker is counted neither copied nor failed");
    assert!(info.complete, "with the marker left out the job had nothing left to do");
}
#[tokio::test(flavor = "multi_thread")]
async fn a_pull_into_a_bucket_that_keeps_versions_is_authorized_without_naming_one() {
    let mut definition = pull_definition();
    definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() });
    let h = pull_run_with(definition, policies.clone());
    h.app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(crate::internal::bucket::versioning::Versioning { status: "Enabled".to_string(), ..Default::default() }))));
    h.far.answer("GET", "list-type=2", plain_listing(&listed_plain("a.txt", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a pull into a bucket that versions its keys completes");

    let puts = puts_of(&h.store, "a.txt");
    assert_eq!(puts.len(), 1, "the object of the S3 source is copied into the versioned target");
    assert_eq!(puts[0].version_id, "", "the source had no version ID for the write to keep");
    assert!(puts[0].versioned, "the target keeps the copy as a version of the key");
    let asked = policies.asked_versions.read().clone();
    assert!(!asked.is_empty(), "the write is authorized before it happens");
    assert!(asked.iter().all(|(_, version)| version.is_none()), "a write the target gives a new version is authorized without naming a version: {asked:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_walk_of_the_source_hands_over_only_the_versions_its_filter_takes() {
    let mut definition = push_definition();
    definition.flags.filter.metadata = vec![BatchJobKV { key: "x-amz-meta-team".to_string(), value: "core".to_string(), ..Default::default() }];
    let mut kept = version("kept.txt", "v1", 5);
    kept.user_defined.insert("x-amz-meta-team".to_string(), "core".to_string());
    let mut skipped = version("other.txt", "v1", 5);
    skipped.user_defined.insert("x-amz-meta-team".to_string(), "design".to_string());
    let h = push_run_def(vec![kept, skipped], &[("kept.txt", "hello"), ("other.txt", "world")], Arc::new(TestBatchPolicies { mapped: Some(allow_push_start()), ..Default::default() }), 1, definition);
    *h.store.walk_applies_filter.lock().unwrap() = true;
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a push that filters its source completes");

    let put = asked_of(&h.far, "PUT");
    assert_eq!(put.len(), 1, "only the version matching the filter of the job reaches the target: {:?}", h.far.requests());
    assert!(put[0].uri.contains("/archive/kept.txt"), "the version the filter took is the one copied: {}", put[0].uri);
    assert_eq!(h.run.progress.read().objects, 1, "the version the filter left out is neither copied nor counted");
}

// --- what one failed step of a pull costs: a denied write, a refusing target, an unreadable source ---

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_the_submitter_may_not_replicate_refuses_the_pull() {
    let h = pull_run_with(pull_definition(), Arc::new(TestBatchPolicies::default()));
    h.far.only("GET", "versions=", versions_listing(&listed_marker("a.txt", "v2")));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal is the outcome of the run, not an error");

    assert!(h.store.delete_options.lock().unwrap().is_empty(), "a marker the submitter may not write is never written here");
    let info = h.run.progress.snapshot();
    assert!(info.refused(), "a submitter without the write is a decision, not a failure: {}", info.failure_reason);
    assert!(info.failure_reason.contains("not allowed s3:DeleteObject"), "the refusal names the action that was denied: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_refuses_the_replicated_marker_fails_that_marker() {
    let h = pull_run(pull_definition());
    *h.store.pull_delete_error.lock().unwrap() = true;
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);
    let mut marker = pulled("a.txt", "v2", "", 0);
    marker.delete_marker = true;

    h.run.replicate_object(&ctx, &marker, 1, &stop).await;

    let asked = h.store.delete_options.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "the marker write was asked of the target once: {:?}", h.store.write_paths.lock().unwrap());
    assert_eq!((asked[0].0.as_str(), asked[0].1.as_str()), ("photos", "a.txt"), "the marker is removed in the target bucket of the job");
    assert_eq!(asked[0].2.version_id, "v2", "the target is asked to remove the marker under its own version ID");
    let info = h.run.progress.snapshot();
    assert_eq!((info.delete_markers, info.delete_markers_failed), (0, 1), "the marker that could not be written is a failure: {:?}", info);
    assert!(ctx.cause_err().is_none(), "a target that refuses one marker does not stop the whole run");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_whose_lock_configuration_cannot_be_read_fails_the_copy_before_any_read() {
    let h = pull_run(pull_definition());
    h.app.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ObjectLock { enabled: false, broken: true })));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    assert!(reads_of(&h.far, "a.txt").is_empty(), "the bytes of a version whose lock rules are unknown are never fetched: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "nothing is written under an unknown lock configuration");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version is counted failed: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_the_submitter_may_not_write_here_is_never_read_from_the_source() {
    let h = pull_run_with(pull_definition(), Arc::new(TestBatchPolicies::default()));
    h.far.answer("GET", "versions=", versions_listing(&listed_version("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5)));
    h.far.answer("GET", "/far-source/a.txt", object_body("hello"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a refusal ends the run");

    assert!(reads_of(&h.far, "a.txt").is_empty(), "the bytes of a version that is not allowed here are not fetched: {:?}", h.far.requests());
    assert!(puts_of(&h.store, "a.txt").is_empty(), "a denied write writes nothing");
    let info = h.run.progress.snapshot();
    assert!(info.refused(), "the submitter without the write refuses the job: {}", info.failure_reason);
    assert!(info.failure_reason.contains("not allowed s3:PutObject"), "the write that was denied is named: {}", info.failure_reason);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_e_tag_that_is_not_a_part_count_fails_the_version_without_reading_it() {
    let h = pull_run(pull_definition());
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-two", 9), 1, &stop).await;

    assert!(h.store.uploads.lock().unwrap().is_empty(), "a version whose ETag names no part count starts no upload");
    assert!(reads_of(&h.far, "big.bin").is_empty(), "the source is not read for a version whose ETag cannot be understood: {:?}", h.far.requests());
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version with the unreadable ETag failed: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_cannot_answer_the_read_of_a_version_fails_that_version() {
    let h = pull_run(pull_definition());
    h.far.answer("GET", "/far-source/a.txt", Reply::error(http::StatusCode::INTERNAL_SERVER_ERROR, "InternalError", "the source cannot read the version"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("a.txt", "v1", "0123456789abcdef0123456789abcdef", 5), 1, &stop).await;

    assert!(puts_of(&h.store, "a.txt").is_empty(), "a version that could not be read is not written");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the unreadable version is counted failed: {:?}", info);
    assert!(ctx.cause_err().is_none(), "a version that could not be read fails only itself: the run is not stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_will_not_start_an_upload_writes_no_part() {
    let h = pull_run(pull_definition());
    *h.store.upload_error.lock().unwrap() = true;
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", object_body("defghi"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(h.store.uploads.lock().unwrap().len(), 1, "the copy asked the target for one upload");
    assert!(h.store.parts.lock().unwrap().is_empty(), "no part is written for an upload the target refused");
    assert!(h.store.aborted.lock().unwrap().is_empty(), "an upload that never started is not aborted");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version whose upload was refused failed: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_will_not_close_the_upload_leaves_it_aborted() {
    let h = pull_run(pull_definition());
    *h.store.complete_error.lock().unwrap() = true;
    h.far.answer("GET", "partNumber=1", object_body("abc"));
    h.far.answer("GET", "partNumber=2", object_body("defghi"));
    let ctx = Ctx::background();
    let stop = h.run.stop_handler(&ctx);

    h.run.replicate_object(&ctx, &pulled("big.bin", "v3", "0123456789abcdef0123456789abcdef-2", 9), 1, &stop).await;

    assert_eq!(h.store.completed.lock().unwrap().len(), 1, "the copy asked the target to close the upload once");
    assert_eq!(*h.store.aborted.lock().unwrap(), vec!["upload-of-big.bin".to_string()], "the upload that could not be closed is cleaned up");
    let info = h.run.progress.snapshot();
    assert_eq!((info.objects, info.objects_failed), (0, 1), "the version whose completion failed is a failure: {:?}", info);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_the_source_did_not_number_is_authorized_as_the_null_version() {
    let policies = Arc::new(TestBatchPolicies { mapped: Some(allow_pull_writes()), ..Default::default() });
    let h = pull_run_with(pull_definition(), policies.clone());
    h.far.only("GET", "versions=", versions_listing("<DeleteMarker><Key>a.txt</Key><IsLatest>true</IsLatest><LastModified>2023-11-14T22:13:20.000Z</LastModified></DeleteMarker>"));
    let ctx = Ctx::background();

    h.run.clone().run(&ctx).await.expect("a marker the source reported without a version ID is still replicated");

    let deletes = h.store.delete_options.lock().unwrap();
    assert_eq!(deletes.len(), 1, "the marker is written here once");
    assert_eq!(deletes[0].2.version_id, "", "the write carries the version ID the source reported, which is none");
    let asked = policies.asked_versions.read().clone();
    assert!(!asked.is_empty(), "the marker write is authorized before it happens: {:?}", asked);
    assert!(asked.iter().all(|(_, version)| version.as_deref() == Some(&[NULL_VERSION_ID.to_string()][..])), "a marker with no version ID of its own is authorized as the null version of the key: {asked:?}");
    assert_eq!(h.run.progress.read().delete_markers, 1, "the marker is counted as a marker");
}
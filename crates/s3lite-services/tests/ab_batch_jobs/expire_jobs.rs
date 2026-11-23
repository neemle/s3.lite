//! Running batch expire jobs over a real object layer: what they remove, what they leave, how they end.
use anyhow::{Result, anyhow};
use crate::common::{Failure, RecordingTransport, allow, install_transport, request, root_credentials, submitter_of};
use s3lite_batch::batch_authz::BatchJobSubmitter;
use s3lite_batch::batch_expire::{BatchJobExpire, BatchJobExpireFilter, BatchJobExpirePurge};
use s3lite_batch::batch_handlers::{BatchJobPool, BatchJobPrefix, BatchJobRequest, new_batch_job_pool};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_retry::is_batch_job_unavailable;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    BUCKET_VERSIONING_CONFIG, BucketConfigUpdates, BucketMetadataStore,
    ENABLED_BUCKET_VERSIONING_CONFIG, ObjectDeleter, ObjectIO, done,
};
use s3lite_service_core::cmd::batch_types::BatchMetricsView;
use s3lite_service_core::cmd::hub_ports::{ReplicationStatsUpdates, TierConfigEditing};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::domain::types::batch_job_common_types::BatchJobNotification;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::start_authorized::{expire_job, info_of};
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;

fn rule(kind: &str, name: &str) -> BatchJobExpireFilter {
    BatchJobExpireFilter { type_: kind.into(), name: name.into(), ..Default::default() }
}

fn expire_of(bucket: &str, rules: Vec<BatchJobExpireFilter>) -> BatchJobExpire {
    BatchJobExpire { api_version: "v1".into(), bucket: bucket.into(), rules, ..Default::default() }
}

fn job_of(id: &str, expire: BatchJobExpire, submitter: BatchJobSubmitter) -> BatchJobRequest {
    BatchJobRequest { expire: Some(expire), ..expire_job(id, "ignored", Some(submitter)) }
}

/// Runs the job as a worker of the pool would and reads the report it left.
async fn run(server: &TestServer, job: &BatchJobRequest) -> (Result<()>, BatchJobInfo) {
    let ctx = Ctx::background();
    let outcome = job.expire.as_ref().unwrap().start(&ctx, server.objects(), job, server.app).await;
    let mut stored = info_of(job);
    stored.load(&ctx, &*server.objects(), job).await.expect("report of the job");
    (outcome, stored)
}

async fn run_as_root(server: &TestServer, id: &str, expire: BatchJobExpire) -> (Result<()>, BatchJobInfo) {
    let job = job_of(id, expire, submitter_of(server, &root_credentials()));
    run(server, &job).await
}

async fn exists(server: &TestServer, bucket: &str, object: &str) -> bool {
    server.objects().get_object_info(&Ctx::background(), bucket, object, ObjectOptions::default()).await.is_ok()
}

async fn version_exists(server: &TestServer, bucket: &str, object: &str, version_id: &str) -> bool {
    server.objects().get_object_info(&Ctx::background(), bucket, object, ObjectOptions { version_id: version_id.into(), ..Default::default() }).await.is_ok()
}

async fn enable_versioning(server: &TestServer, bucket: &str) {
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&Ctx::background(), bucket, BUCKET_VERSIONING_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG.clone()).await.expect("versioning");
}

fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_removes_the_objects_its_rule_matches_in_batches_and_leaves_the_others() {
    let server = TestServer::start("expire-unversioned").await;
    server.make_bucket("bucket").await;
    for index in 0..25 {
        server.put_object("bucket", &format!("logs/{index:02}.log"), b"log").await;
    }
    server.put_object("bucket", "keep.txt", b"text").await;
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::from_millis(1);

    let (outcome, report) = run_as_root(&server, "job-unversioned", expire_of("bucket", vec![rule("object", "*.log")])).await;
    outcome.unwrap();
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::ZERO;
    assert!(report.complete && !report.failed, "{:?}", (report.failure_reason, report.objects_failed));
    assert_eq!(report.objects, 25);
    assert!(!exists(&server, "bucket", "logs/00.log").await && !exists(&server, "bucket", "logs/24.log").await);
    assert!(exists(&server, "bucket", "keep.txt").await);
    assert_eq!(report.job_type, "expire");
    assert!(server.app.batch.batch_jobs_metrics.report("job-unversioned").jobs.contains_key("job-unversioned"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_without_a_matching_rule_removes_nothing_and_completes() {
    let server = TestServer::start("expire-nomatch").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.txt", b"text").await;
    let (outcome, report) = run_as_root(&server, "job-nomatch", expire_of("bucket", vec![rule("object", "*.log")])).await;
    outcome.unwrap();
    assert!(report.complete && report.objects == 0);
    assert!(exists(&server, "bucket", "a.txt").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_walk_is_limited_to_the_prefixes_of_the_job() {
    let server = TestServer::start("expire-prefix").await;
    server.make_bucket("bucket").await;
    for key in ["a/1", "b/1", "c/1", "a/x/2"] {
        server.put_object("bucket", key, b"data").await;
    }
    let expire = BatchJobExpire { prefix: BatchJobPrefix(vec!["b/".into(), "a/".into(), "a/x/".into()]), ..expire_of("bucket", vec![rule("object", "")]) };
    let (outcome, report) = run_as_root(&server, "job-prefix", expire).await;
    outcome.unwrap();
    assert!(report.complete);
    assert!(!exists(&server, "bucket", "a/1").await && !exists(&server, "bucket", "a/x/2").await && !exists(&server, "bucket", "b/1").await);
    assert!(exists(&server, "bucket", "c/1").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rule_that_retains_versions_removes_the_older_ones_only() {
    let server = TestServer::start("expire-retain").await;
    server.make_bucket("bucket").await;
    enable_versioning(&server, "bucket").await;
    let mut versions = Vec::new();
    for round in 0..4 {
        versions.push(server.put_object_with("bucket", "doc", format!("round {round}").as_bytes(), versioned()).await.version_id);
    }
    let retaining = BatchJobExpireFilter { purge: BatchJobExpirePurge { retain_versions: 2, ..Default::default() }, ..rule("object", "") };
    let (outcome, report) = run_as_root(&server, "job-retain", expire_of("bucket", vec![retaining])).await;
    outcome.unwrap();
    assert!(report.complete, "{}", report.failure_reason);
    assert_eq!(report.objects, 2);
    assert!(version_exists(&server, "bucket", "doc", &versions[3]).await && version_exists(&server, "bucket", "doc", &versions[2]).await);
    assert!(!version_exists(&server, "bucket", "doc", &versions[1]).await && !version_exists(&server, "bucket", "doc", &versions[0]).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_whose_latest_version_is_a_delete_marker_is_expired_by_a_deleted_rule() {
    let server = TestServer::start("expire-deleted") .await;
    server.make_bucket("bucket").await;
    enable_versioning(&server, "bucket").await;
    let first = server.put_object_with("bucket", "gone", b"one", versioned()).await.version_id;
    let second = server.put_object_with("bucket", "gone", b"two", versioned()).await.version_id;
    ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), "bucket", "gone", versioned()).await.expect("delete marker");
    server.put_object_with("bucket", "alive", b"alive", versioned()).await;

    let (outcome, report) = run_as_root(&server, "job-deleted", expire_of("bucket", vec![rule("deleted", "")])).await;
    outcome.unwrap();
    assert!(report.complete, "{}", report.failure_reason);
    assert_eq!(report.delete_markers, 1);
    assert!(!version_exists(&server, "bucket", "gone", &first).await && !version_exists(&server, "bucket", "gone", &second).await);
    assert!(exists(&server, "bucket", "alive").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn versions_under_a_latest_version_no_rule_matches_are_skipped() {
    let server = TestServer::start("expire-latest-nomatch").await;
    server.make_bucket("bucket").await;
    enable_versioning(&server, "bucket").await;
    let old = server.put_object_with("bucket", "k.log", b"old", versioned()).await.version_id;
    server.put_object_with("bucket", "k.log", b"new", versioned()).await;
    // the rule matches delete markers only: the latest version of the key is a regular one
    let (outcome, report) = run_as_root(&server, "job-skip", expire_of("bucket", vec![rule("deleted", "")])).await;
    outcome.unwrap();
    assert!(report.complete && report.objects == 0);
    assert!(version_exists(&server, "bucket", "k.log", &old).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_object_lock_protects_is_left_and_counted() {
    let server = TestServer::start("expire-locked").await;
    server.make_bucket_with("bucket", MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await;
    let hold = ObjectOptions { user_defined: [("x-amz-object-lock-legal-hold".to_string(), "ON".to_string())].into_iter().collect(), ..Default::default() };
    server.put_object_with("bucket", "held.log", b"held", hold).await;
    server.put_object("bucket", "free.log", b"free").await;
    let (outcome, report) = run_as_root(&server, "job-locked", expire_of("bucket", vec![rule("object", "*.log")])).await;
    outcome.unwrap();
    assert!(report.complete && !report.failed);
    assert_eq!(report.keys_refused, 1, "the purge of the key was refused as a whole");
    assert!(exists(&server, "bucket", "held.log").await);
    assert!(!exists(&server, "bucket", "free.log").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_version_of_a_retained_key_is_skipped() {
    let server = TestServer::start("expire-locked-version").await;
    server.make_bucket_with("bucket", MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await;
    enable_versioning(&server, "bucket").await;
    let hold = ObjectOptions { versioned: true, user_defined: [("x-amz-object-lock-legal-hold".to_string(), "ON".to_string())].into_iter().collect(), ..Default::default() };
    let protected = server.put_object_with("bucket", "k", b"one", hold).await.version_id;
    let unprotected = server.put_object_with("bucket", "k", b"two", versioned()).await.version_id;
    server.put_object_with("bucket", "k", b"three", versioned()).await;
    let retaining = BatchJobExpireFilter { purge: BatchJobExpirePurge { retain_versions: 1, ..Default::default() }, ..rule("object", "") };
    let (outcome, report) = run_as_root(&server, "job-locked-version", expire_of("bucket", vec![retaining])).await;
    outcome.unwrap();
    assert_eq!(report.versions_skipped_locked, 1);
    assert!(version_exists(&server, "bucket", "k", &protected).await);
    assert!(!version_exists(&server, "bucket", "k", &unprotected).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_that_may_not_delete_ends_the_job_with_a_refusal() {
    let server = TestServer::start("expire-denied").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    let readonly = allow(&["s3:ListBucket", "s3:ListBucketVersions", "s3:GetObject", "s3:GetObjectVersion"], &["arn:aws:s3:::*"]);
    let reader = server.add_user("reader", "reader-secret-key", Some(&readonly)).await;
    let job = job_of("job-readonly", expire_of("bucket", vec![rule("object", "*.log")]), submitter_of(&server, &reader));
    let (outcome, report) = run(&server, &job).await;
    outcome.unwrap();
    assert!(report.failed && !report.complete, "{report:?}");
    assert!(report.failure_reason.contains("is not allowed"), "{}", report.failure_reason);
    assert!(exists(&server, "bucket", "a.log").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_versioned_delete_of_a_submitter_that_may_not_delete_ends_the_job_too() {
    let server = TestServer::start("expire-denied-versions").await;
    server.make_bucket("bucket").await;
    enable_versioning(&server, "bucket").await;
    for round in 0..3 {
        server.put_object_with("bucket", "doc", format!("{round}").as_bytes(), versioned()).await;
    }
    let readonly = allow(&["s3:ListBucket", "s3:ListBucketVersions", "s3:GetObject", "s3:GetObjectVersion"], &["arn:aws:s3:::*"]);
    let reader = server.add_user("reader", "reader-secret-key", Some(&readonly)).await;
    let retaining = BatchJobExpireFilter { purge: BatchJobExpirePurge { retain_versions: 1, ..Default::default() }, ..rule("object", "") };
    let job = job_of("job-readonly-versions", expire_of("bucket", vec![retaining]), submitter_of(&server, &reader));
    let (outcome, report) = run(&server, &job).await;
    outcome.unwrap();
    assert!(report.failed, "{report:?}");
    assert!(report.failure_reason.contains("is not allowed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_over_a_bucket_that_cannot_be_listed_pauses_with_the_listing_error() {
    let server = TestServer::start("expire-nobucket").await;
    // the name is refused by the listing before any drive is asked
    let job = job_of("job-nobucket", expire_of("Not_A_Bucket", vec![rule("object", "")]), submitter_of(&server, &root_credentials()));
    let ctx = Ctx::background();
    let error = job.expire.as_ref().unwrap().start(&ctx, server.objects(), &job, server.app).await.failure();
    assert!(is_batch_job_unavailable(&error), "{error}");
    assert!(error.to_string().contains("object listing unavailable"), "{error}");
    let mut stored = info_of(&job);
    stored.load(&ctx, &*server.objects(), &job).await.unwrap();
    assert!(!stored.complete && !stored.failed);
    assert!(stored.paused_reason.contains("object listing unavailable"), "{}", stored.paused_reason);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_a_cancelled_context_does_not_complete() {
    let server = TestServer::start("expire-cancelled").await;
    server.make_bucket("bucket").await;
    for index in 0..5 {
        server.put_object("bucket", &format!("k{index}.log"), b"log").await;
    }
    let job = job_of("job-cancelled", expire_of("bucket", vec![rule("object", "")]), submitter_of(&server, &root_credentials()));
    let ctx = Ctx::background().child();
    ctx.cancel_with_cause(Some(anyhow!("the pool is shutting down")));
    let outcome = job.expire.as_ref().unwrap().start(&ctx, server.objects(), &job, server.app).await;
    assert!(outcome.is_err(), "a job of a context that ended does not complete");
    let mut stored = info_of(&job);
    let _ = stored.load(&Ctx::background(), &*server.objects(), &job).await;
    assert!(!stored.complete && !stored.failed, "the work after the cursor stays pending");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_resumes_after_the_key_its_report_names() {
    let server = TestServer::start("expire-resume").await;
    server.make_bucket("bucket").await;
    for key in ["a", "b", "c", "d"] {
        server.put_object("bucket", key, b"data").await;
    }
    let job = job_of("job-resume", expire_of("bucket", vec![rule("object", "")]), submitter_of(&server, &root_credentials()));
    let mut earlier = info_of(&job);
    earlier.object = "b".into();
    earlier.bucket = "bucket".into();
    earlier.update_after(&Ctx::background(), &*server.objects(), Duration::ZERO, &job).await.unwrap();
    let (outcome, report) = run(&server, &job).await;
    outcome.unwrap();
    assert!(report.complete);
    assert!(exists(&server, "bucket", "a").await && exists(&server, "bucket", "b").await, "done by the earlier run");
    assert!(!exists(&server, "bucket", "c").await && !exists(&server, "bucket", "d").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_is_complete_is_not_run_again() {
    let server = TestServer::start("expire-complete").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a", b"data").await;
    let job = job_of("job-complete", expire_of("bucket", vec![rule("object", "")]), submitter_of(&server, &root_credentials()));
    let mut done = info_of(&job);
    done.complete = true;
    done.update_after(&Ctx::background(), &*server.objects(), Duration::ZERO, &job).await.unwrap();
    let (outcome, _) = run(&server, &job).await;
    outcome.unwrap();
    assert!(exists(&server, "bucket", "a").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_outcome_of_a_job_is_sent_to_its_notification_endpoint() {
    let server = TestServer::start("expire-notified").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    let transport = RecordingTransport::answering(200);
    install_transport(&server, transport.clone());
    let expire = BatchJobExpire { notification_cfg: BatchJobNotification { endpoint: "http://notify.example/done".into(), ..Default::default() }, ..expire_of("bucket", vec![rule("object", "*.log")]) };
    let (outcome, _) = run_as_root(&server, "job-notified", expire.clone()).await;
    outcome.unwrap();
    let seen = transport.seen.lock().clone();
    assert_eq!(seen.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&seen[0].2).unwrap();
    assert_eq!(body["jobID"], "job-notified");

    // an endpoint that refuses the notification does not fail the job
    server.put_object("bucket", "b.log", b"log").await;
    install_transport(&server, RecordingTransport::answering(500));
    let (outcome, _) = run_as_root(&server, "job-notified-again", expire).await;
    outcome.unwrap();
}

/// The object of the pooled job is gone and the pool no longer lists the job as running.
async fn job_pooled_has_expired(server: &TestServer, pool: &BatchJobPool) -> bool {
    let state = pool.jmu.lock().job_owners.get("job-pooled").map(|owner| owner.state.clone()).unwrap_or_default();
    !exists(server, "bucket", "a.log").await && state != "running"
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_job_pool_runs_a_queued_expire_job_to_its_end() {
    let server = TestServer::start("expire-pool").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    let pool = new_batch_job_pool(Ctx::background().child(), server.objects(), 2, server.app);
    let job = job_of("job-pooled", expire_of("bucket", vec![rule("object", "*.log")]), submitter_of(&server, &root_credentials()));
    let mut request = BatchJobRequest { id: "job-pooled".into(), expire: job.expire.clone(), submitter: job.submitter.clone(), started: job.started, ..Default::default() };
    request.save(server.app, &Ctx::background(), &*server.objects()).await.unwrap();
    pool.queue_job(request).unwrap();
    let finished = tokio::time::timeout(Duration::from_secs(60), async {
        while !job_pooled_has_expired(&server, &pool).await {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(finished.is_ok(), "the worker of the pool expired the object");
    pool.ctx.cancel();
}

//! Before a batch job runs, its submitter is checked again: a refusal ends the job for good and is recorded in its report, an
//! outage pauses it.
use anyhow::anyhow;
use crate::common::{Failure, allow, bare_state, root_credentials, submitter_of};
use s3lite_batch::batch_authz::BatchJobSubmitter;
use s3lite_batch::batch_expire::{BatchJobExpire, batch_load_and_authorize};
use s3lite_batch::batch_handlers::BatchJobRequest;
use s3lite_batch::batch_job_info::{BatchJobInfo, BatchJobInfoRef};
use s3lite_batch::batch_retry::{BatchRun, is_batch_job_unavailable};
use s3lite_batch::batch_rotate::BatchJobKeyRotateV1;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{done, save_config};
use s3lite_service_core::cmd::batch_types::BatchMetricsView;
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
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

pub fn expire_job(id: &str, bucket: &str, submitter: Option<BatchJobSubmitter>) -> BatchJobRequest {
    BatchJobRequest {
        id: id.to_string(),
        user: "tester".into(),
        started: s3lite_time::Timestamp::now(),
        expire: Some(BatchJobExpire { api_version: "v1".into(), bucket: bucket.into(), ..Default::default() }),
        submitter: submitter.map(Arc::new),
        ..Default::default()
    }
}

pub fn info_of(job: &BatchJobRequest) -> BatchJobInfo {
    BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), start_time: job.started, ..Default::default() }
}

async fn stored_report(server: &TestServer, job: &BatchJobRequest) -> BatchJobInfo {
    let mut stored = BatchJobInfo::default();
    stored.load(&Ctx::background(), &*server.objects(), job).await.expect("report");
    stored
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_an_allowed_submitter_goes_on_and_its_report_is_saved_with_the_authorized_version() {
    let server = TestServer::start("startauth-allowed").await;
    server.make_bucket("bucket").await;
    let job = expire_job("job-ok", "bucket", Some(submitter_of(&server, &root_credentials())));
    let mut info = info_of(&job);
    info.paused_reason = "paused before".into();
    let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
    assert!(!done && error.is_none());
    assert!(info.paused_reason.is_empty(), "the job is no longer paused");
    let stored = stored_report(&server, &job).await;
    assert_eq!(stored.job_id, "job-ok");
    assert!(stored.failure_reason.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_submitter_is_refused_fails_and_stays_failed() {
    let server = TestServer::start("startauth-refused").await;
    server.make_bucket("bucket").await;
    let nobody = server.add_user("nobody", "nobody-secret-key", None).await;
    let job = expire_job("job-denied", "bucket", Some(submitter_of(&server, &nobody)));
    let mut info = info_of(&job);
    let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
    assert!(done && error.is_none());
    assert!(info.refused() && info.failed && !info.complete);
    assert!(info.failure_reason.contains("is not allowed"), "{}", info.failure_reason);
    let stored = stored_report(&server, &job).await;
    assert!(stored.failed && stored.failure_reason.contains("is not allowed"));
    assert!(server.app.batch.batch_jobs_metrics.report("job-denied").jobs.contains_key("job-denied"));

    // a refused job is not judged again, even when the submitter would be allowed now
    let allowed = server.add_user("nobody", "nobody-secret-key", Some(&allow(&["s3:*"], &["arn:aws:s3:::*"]))).await;
    drop(allowed);
    let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
    assert!(done && error.is_none() && info.refused());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_is_not_exactly_one_kind_of_job_is_refused() {
    let server = TestServer::start("startauth-sections").await;
    server.make_bucket("bucket").await;
    let mut job = expire_job("job-two", "bucket", Some(submitter_of(&server, &root_credentials())));
    job.key_rotate = Some(BatchJobKeyRotateV1 { bucket: "bucket".into(), ..Default::default() });
    let mut info = info_of(&job);
    let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
    assert!(done && error.is_none() && info.refused());
    assert!(info.failure_reason.contains("exactly one job type"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_without_a_recorded_submitter_is_refused() {
    let server = TestServer::start("startauth-unsigned").await;
    server.make_bucket("bucket").await;
    let job = expire_job("job-unsigned", "bucket", None);
    let mut info = info_of(&job);
    let (done, error) = info.start_authorized(server.app, &Ctx::background(), &*server.objects(), &job).await;
    assert!(done && error.is_none() && info.refused());
    assert!(info.failure_reason.contains("submit it again"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outage_of_the_iam_pauses_the_job_and_reports_the_outage() {
    let server = TestServer::start("startauth-outage").await;
    server.make_bucket("bucket").await;
    let job = expire_job("job-outage", "bucket", Some(submitter_of(&server, &root_credentials())));
    let mut info = info_of(&job);
    // a state whose IAM has not loaded: the check cannot be made
    let (done, error) = info.start_authorized(bare_state(), &Ctx::background(), &*server.objects(), &job).await;
    assert!(done);
    let error = error.expect("the outage is reported");
    assert!(is_batch_job_unavailable(&error), "{error}");
    assert!(!info.refused());
    assert!(!info.paused_reason.is_empty());
    assert!(stored_report(&server, &job).await.paused_reason.contains("IAM is not initialized"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pause_does_not_override_a_refusal_that_is_recorded_already() {
    let mut info = BatchJobInfo::default();
    info.refuse(&anyhow!("no way"));
    assert_eq!((info.failure_reason.as_str(), info.failed, info.complete, info.refused()), ("no way", true, false, true));
    info.refuse(&anyhow!("another reason"));
    assert_eq!(info.failure_reason, "no way", "the first reason stays");
    info.pause(&anyhow!("waiting for disks"));
    assert!(info.paused_reason.is_empty() && info.failed);

    let mut paused = BatchJobInfo { complete: true, failed: true, ..Default::default() };
    paused.pause(&anyhow!("waiting for disks"));
    assert_eq!((paused.paused_reason.as_str(), paused.complete, paused.failed), ("waiting for disks", false, false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_pause_returns_the_cause_and_an_unsaveable_pause_is_an_outage_of_its_own() {
    let server = TestServer::start("startauth-save-paused").await;
    let job = expire_job("job-paused", "bucket", Some(submitter_of(&server, &root_credentials())));
    let ctx = Ctx::background();
    let mut info = info_of(&job);
    let error = info.save_paused(server.app, BatchRun { ctx: &ctx, api: &*server.objects(), job: &job }, anyhow!("disk gone")).await.failure();
    assert_eq!(error.to_string(), "disk gone");
    assert!(stored_report(&server, &job).await.paused_reason.contains("disk gone"));

    // a job that is none of the three kinds cannot be saved
    let kindless = BatchJobRequest { id: "kindless".into(), ..Default::default() };
    let mut info = BatchJobInfo { job_id: "kindless".into(), ..Default::default() };
    let error = info.save_paused(server.app, BatchRun { ctx: &ctx, api: &*server.objects(), job: &kindless }, anyhow!("disk gone")).await.failure();
    assert!(is_batch_job_unavailable(&error));
    assert!(error.to_string().contains("saving paused job"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loading_the_progress_of_a_job_decides_whether_it_runs() {
    let server = TestServer::start("startauth-load") .await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let job = expire_job("job-load", "bucket", Some(submitter_of(&server, &root_credentials())));

    // a job without a report yet runs
    let mut info = info_of(&job);
    assert!(batch_load_and_authorize(BatchJobInfoRef(&mut info), &ctx, &*server.objects(), &job, server.app).await.unwrap());

    // a report that cannot be read is an outage
    let path = info.get_job_report_path().unwrap();
    save_config(&ctx, &server.objects(), &path, b"broken report").await.unwrap();
    let mut unreadable = info_of(&job);
    let error = batch_load_and_authorize(BatchJobInfoRef(&mut unreadable), &ctx, &*server.objects(), &job, server.app).await.failure();
    assert!(is_batch_job_unavailable(&error) && error.to_string().contains("loading job progress"), "{error}");

    // a complete job is not run again
    let mut complete = info_of(&job);
    complete.complete = true;
    complete.update_after(&ctx, &*server.objects(), std::time::Duration::ZERO, &job).await.unwrap();
    let mut loaded = info_of(&job);
    assert!(!batch_load_and_authorize(BatchJobInfoRef(&mut loaded), &ctx, &*server.objects(), &job, server.app).await.unwrap());
    assert!(loaded.complete);

    // a refused job is not run, and neither is one whose submitter is refused now
    let nobody = server.add_user("nobody", "nobody-secret-key", None).await;
    let refused_job = expire_job("job-refused", "bucket", Some(submitter_of(&server, &nobody)));
    let mut refused = info_of(&refused_job);
    assert!(!batch_load_and_authorize(BatchJobInfoRef(&mut refused), &ctx, &*server.objects(), &refused_job, server.app).await.unwrap());
    assert!(refused.refused());

    // an outage while the submitter is checked is returned
    let mut paused = info_of(&job_without_report("job-outage-load", &server));
    let outage_job = job_without_report("job-outage-load", &server);
    let error = batch_load_and_authorize(BatchJobInfoRef(&mut paused), &ctx, &*server.objects(), &outage_job, bare_state()).await.failure();
    assert!(is_batch_job_unavailable(&error));
}

fn job_without_report(id: &str, server: &TestServer) -> BatchJobRequest {
    expire_job(id, "bucket", Some(submitter_of(server, &root_credentials())))
}

//! The records of batch jobs over drives that fail: a record that cannot be read is no missing job, a report that cannot be
//! saved is told to the caller, and a report of another kind than the job is refused.
use crate::common::*;
use crate::prelude::*;
use crate::start_authorized::{expire_job, info_of};
use s3lite_ctx::Ctx;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_record_that_cannot_be_read_is_no_missing_job_and_the_listing_of_the_reports_fails_with_the_drives() {
    let (server, faults) = TestServer::start_faulty("store-faults").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    let mut job = expire_job("job-stored", "bucket", Some(submitter_of(&server, &root_credentials())));
    job.save(server.app, &ctx, &*api).await.unwrap();
    let mut info = info_of(&job);
    info.update_after(&ctx, &*api, Duration::ZERO, &job).await.unwrap();

    for drive in 0..4 {
        faults.inject(Rule::failing(Op::ReadXl, drive));
        faults.inject(Rule::failing(Op::ReadVersion, drive));
    }
    let error = info_of(&job).load(&ctx, &*api, &job).await.failure();
    assert!(!s3lite_errkit::has(&error, &BatchError::NoSuchJob), "{error:#}");
    assert!(info_of(&job).load_or_init(&ctx, &*api, &job).await.is_err());
    let mut request = BatchJobRequest::default();
    let error = request.load(&ctx, &*api, "batch-jobs/job-stored").await.failure();
    assert!(!s3lite_errkit::has(&error, &BatchError::NoSuchJob), "{error:#}");
    faults.clear();

    for drive in 0..4 {
        faults.inject(Rule::failing(Op::DiskInfo, drive));
    }
    assert!(server.app.batch.job_metrics().init(&ctx, &*api).await.is_err(), "the reports cannot be listed");
    faults.clear();
    server.app.batch.job_metrics().init(&ctx, &*api).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_report_of_another_kind_than_its_job_is_not_saved_and_the_saves_that_fail_are_told() {
    let (server, faults) = TestServer::start_faulty("store-faults-save").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    let job = expire_job("job-report", "bucket", Some(submitter_of(&server, &root_credentials())));

    let mut other_kind = BatchJobInfo { job_id: "job-report".into(), job_type: "bogus".into(), ..Default::default() };
    assert!(other_kind.update_after(&ctx, &*api, Duration::ZERO, &job).await.is_err());

    let mut info = info_of(&job);
    for drive in 0..4 {
        faults.inject(Rule::failing(Op::RenameData, drive));
    }
    assert!(info.update_after(&ctx, &*api, Duration::ZERO, &job).await.is_err(), "the drives refuse the report");
    faults.clear();
    info.update_after(&ctx, &*api, Duration::ZERO, &job).await.unwrap();
}

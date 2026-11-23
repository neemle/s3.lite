//! The progress record of a batch job: how it is counted, stored in the report of the job and read back.
use crate::common::{Failure, request, root_credentials, submitter_of};
use s3lite_batch::batch_expire::BatchJobExpire;
use s3lite_batch::batch_handlers::{BATCH_AUTHORIZED_REPORT_VERSION, BatchJobRequest};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_replicate::BatchJobReplicateV1;
use s3lite_batch::batch_rotate::BatchJobKeyRotateV1;
use s3lite_config::internal::config::api;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{read_config, save_config};
use s3lite_service_core::cmd::batch_types::BatchError;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::domain::types::typed_errors::RequestError;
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
use s3lite_services::admin_types;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::time::Duration;

fn request_of(kind: &str, with_submitter: bool, server: &TestServer) -> BatchJobRequest {
    let mut request = expire_job("job-info", "bucket", with_submitter.then(|| submitter_of(server, &root_credentials())));
    request.expire = None;
    match kind {
        "replicate" => request.replicate = Some(BatchJobReplicateV1::default()),
        "rotate" => request.key_rotate = Some(BatchJobKeyRotateV1::default()),
        "expire" => request.expire = Some(BatchJobExpire::default()),
        _ => {}
    }
    request
}

fn report_bytes(format: u16, version: u16, info: &BatchJobInfo) -> Vec<u8> {
    let mut bytes = format.to_le_bytes().to_vec();
    bytes.extend_from_slice(&version.to_le_bytes());
    bytes.extend_from_slice(&info.marshal_msg(Vec::new()).unwrap());
    bytes
}

#[test]
fn the_report_path_of_a_progress_record_follows_its_job_type() {
    let path_of = |job_type: &str| BatchJobInfo { job_id: "j".into(), job_type: job_type.into(), ..Default::default() }.get_job_report_path();
    assert_eq!(path_of("replicate").unwrap(), "batch-jobs/reports/j/batch-replicate.bin");
    assert_eq!(path_of("keyrotate").unwrap(), "batch-jobs/reports/j/batch-rotate.bin");
    assert_eq!(path_of("expire").unwrap(), "batch-jobs/reports/j/batch-expire.bin");
    assert!(path_of("weird").failure().to_string().contains("unknown job type: weird"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_without_a_report_starts_with_the_version_of_its_kind() {
    let server = TestServer::start("info-init").await;
    let ctx = Ctx::background();
    for (kind, version) in [("replicate", 1), ("rotate", 1), ("expire", 1)] {
        let request = request_of(kind, false, &server);
        let mut info = info_of(&request);
        info.load_or_init(&ctx, &*server.objects(), &request).await.unwrap();
        assert_eq!(info.version, version, "{kind}");
    }
    let kindless = request_of("none", false, &server);
    let mut info = BatchJobInfo::default();
    let error = info.load_or_init(&ctx, &*server.objects(), &kindless).await.failure();
    assert!(error.to_string().contains("unknown job type"), "{error}");

    // a report with another error than a missing file is returned
    let request = request_of("expire", false, &server);
    save_config(&ctx, &server.objects(), "batch-jobs/reports/job-info/batch-expire.bin", b"garbage that is no report").await.unwrap();
    let mut info = info_of(&request);
    assert!(info.load_or_init(&ctx, &*server.objects(), &request).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_report_is_read_back_and_the_checks_of_its_header_and_content_refuse_what_is_not_one() {
    let server = TestServer::start("info-load").await;
    let ctx = Ctx::background();
    let api = server.objects();
    let path = "batch-jobs/reports/job-info/batch-expire.bin";
    let good = BatchJobInfo { version: 1, job_id: "job-info".into(), job_type: "expire".into(), objects: 4, ..Default::default() };

    save_config(&ctx, &api, path, &report_bytes(1, 1, &good)).await.unwrap();
    let mut loaded = BatchJobInfo { job_type: "expire".into(), ..Default::default() };
    loaded.load_by_path(&ctx, &*api, path).await.unwrap();
    assert_eq!((loaded.job_id.as_str(), loaded.objects), ("job-info", 4));

    // the version of a report of a job with a submitter is accepted as well
    save_config(&ctx, &api, path, &report_bytes(1, BATCH_AUTHORIZED_REPORT_VERSION, &good)).await.unwrap();
    loaded.load_by_path(&ctx, &*api, path).await.unwrap();

    save_config(&ctx, &api, path, &report_bytes(7, 1, &good)).await.unwrap();
    assert!(loaded.load_by_path(&ctx, &*api, path).await.failure().to_string().contains("unknown format: 7"));
    save_config(&ctx, &api, path, &report_bytes(1, 9, &good)).await.unwrap();
    assert!(loaded.load_by_path(&ctx, &*api, path).await.failure().to_string().contains("unknown version: 9"));
    save_config(&ctx, &api, path, &report_bytes(1, 1, &BatchJobInfo { version: 5, ..good })).await.unwrap();
    assert!(loaded.load_by_path(&ctx, &*api, path).await.failure().to_string().contains("unexpected batch"));
    save_config(&ctx, &api, path, b"abc").await.unwrap();
    assert!(loaded.load_by_path(&ctx, &*api, path).await.failure().to_string().contains("no data"));
    save_config(&ctx, &api, path, &[1, 0, 1, 0, 0xc1]).await.unwrap();
    assert!(loaded.load_by_path(&ctx, &*api, path).await.is_err(), "a body that is no record");

    // a report that is empty reads as a report that is not there
    save_config(&ctx, &api, path, b"").await.unwrap();
    let mut fresh = BatchJobInfo::default();
    assert!(s3lite_errkit::has(&fresh.load_by_path(&ctx, &*api, path).await.failure(), &BatchError::NoSuchJob));

    let error = loaded.load_by_path(&ctx, &*api, "batch-jobs/reports/job-info/unknown.bin").await.failure();
    assert!(error.to_string().contains("no supported batch job request"));
    assert!(s3lite_errkit::has(&loaded.load_by_path(&ctx, &*api, "batch-jobs/reports/nothing/batch-expire.bin").await.failure(), &BatchError::NoSuchJob));
    assert!(s3lite_errkit::has(&loaded.load_by_path(&ctx, &*api, "batch-jobs/reports/nothing/batch-rotate.bin").await.failure(), &BatchError::NoSuchJob));
    assert!(s3lite_errkit::has(&loaded.load_by_path(&ctx, &*api, "batch-jobs/reports/nothing/batch-replicate.bin").await.failure(), &BatchError::NoSuchJob));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_report_is_saved_at_most_as_often_as_asked_and_by_the_kind_of_its_job() {
    let server = TestServer::start("info-update").await;
    let ctx = Ctx::background();
    let api = server.objects();
    for kind in ["replicate", "rotate", "expire"] {
        let request = request_of(kind, false, &server);
        let mut info = info_of(&request);
        info.update_after(&ctx, &*api, Duration::ZERO, &request).await.unwrap();
        let mut stored = info_of(&request);
        stored.load(&ctx, &*api, &request).await.unwrap();
        assert_eq!(stored.version, 1);
    }

    let request = request_of("expire", true, &server);
    let mut info = info_of(&request);
    info.update_after(&ctx, &*api, Duration::ZERO, &request).await.unwrap();
    let bytes = read_config(&ctx, &api, "batch-jobs/reports/job-info/batch-expire.bin").await.unwrap();
    assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), BATCH_AUTHORIZED_REPORT_VERSION, "a job with a submitter has the report version of the authorized jobs");

    // saved a moment ago: not again
    info.objects = 99;
    info.update_after(&ctx, &*api, Duration::from_secs(3600), &request).await.unwrap();
    let mut stored = info_of(&request);
    stored.load(&ctx, &*api, &request).await.unwrap();
    assert_eq!(stored.objects, 0);

    let kindless = request_of("none", false, &server);
    let error = info.update_after(&ctx, &*api, Duration::ZERO, &kindless).await.failure();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
}

#[test]
fn a_copy_of_the_progress_keeps_the_counts_and_not_the_lock() {
    let info = BatchJobInfo {
        version: 1,
        job_id: "j".into(),
        job_type: "expire".into(),
        retry_attempts: 2,
        complete: true,
        failed: true,
        bucket: "b".into(),
        object: "o".into(),
        objects: 1,
        objects_failed: 2,
        delete_markers: 3,
        delete_markers_failed: 4,
        bytes_transferred: 5,
        bytes_failed: 6,
        attempts: 7,
        versions_skipped_locked: 8,
        keys_refused: 9,
        failure_reason: "f".into(),
        paused_reason: "p".into(),
        ..Default::default()
    };
    let copy = info.clone();
    assert_eq!((copy.objects, copy.objects_failed, copy.delete_markers, copy.delete_markers_failed, copy.bytes_transferred, copy.bytes_failed), (1, 2, 3, 4, 5, 6));
    assert_eq!((copy.attempts, copy.versions_skipped_locked, copy.keys_refused, copy.failure_reason.as_str(), copy.paused_reason.as_str()), (7, 8, 9, "f", "p"));
    assert!(copy.complete && copy.failed && copy.retry_attempts == 2);
    assert_eq!((copy.bucket.as_str(), copy.object.as_str()), ("b", "o"));
}

#[test]
fn the_outcome_of_an_item_is_counted_by_its_kind_and_result() {
    let mut info = BatchJobInfo::default();
    info.count_item(10, false, true);
    info.count_item(10, true, true);
    info.count_item(20, false, false);
    info.count_item(20, true, false);
    assert_eq!((info.attempts, info.objects, info.delete_markers, info.bytes_transferred), (4, 1, 1, 10));
    assert_eq!((info.objects_failed, info.delete_markers_failed, info.bytes_failed), (1, 1, 20));
    assert!(info.expire_failures());
    assert!(!BatchJobInfo::default().expire_failures());
    assert!(BatchJobInfo { delete_markers_failed: 1, ..Default::default() }.expire_failures());
}

#[test]
fn the_last_item_of_a_replication_is_remembered_when_it_succeeded() {
    let mut info = BatchJobInfo::default();
    let object = ObjectInfo { name: "key".into(), size: 7, ..Default::default() };
    info.track_current_bucket_object("bucket", &object, true);
    assert_eq!((info.bucket.as_str(), info.object.as_str(), info.objects, info.bytes_transferred), ("bucket", "key", 1, 7));
    info.track_current_bucket_object("other", &ObjectInfo { name: "next".into(), size: 3, ..Default::default() }, false);
    assert_eq!((info.bucket.as_str(), info.object.as_str(), info.objects_failed, info.bytes_failed), ("bucket", "key", 1, 3));

    info.complete = true;
    info.failed = true;
    info.reset_replication_attempt();
    assert!(!info.complete && !info.failed);
    assert_eq!((info.objects, info.objects_failed, info.bytes_transferred, info.bytes_failed, info.delete_markers, info.versions_skipped_locked), (0, 0, 0, 0, 0, 0));
    assert!(info.bucket.is_empty() && info.object.is_empty());
}

#[test]
fn the_metric_of_a_job_has_the_section_of_its_type() {
    let metric_of = |job_type: &str| BatchJobInfo { job_id: "j".into(), job_type: job_type.into(), objects: 3, start_time: Timestamp::now(), retry_attempts: 2, ..Default::default() }.metric();
    let replicate = metric_of(&admin_types::BATCH_JOB_REPLICATE.to_string());
    assert_eq!(replicate.replicate.as_ref().unwrap().objects, 3);
    assert!(replicate.key_rotate.is_none() && replicate.expired.is_none());
    let rotate = metric_of(&admin_types::BATCH_JOB_KEY_ROTATE.to_string());
    assert_eq!(rotate.key_rotate.as_ref().unwrap().objects, 3);
    let expire = metric_of(&admin_types::BATCH_JOB_EXPIRE.to_string());
    assert_eq!(expire.expired.as_ref().unwrap().objects, 3);
    assert_eq!(expire.retry_attempts, 2);
    let other = metric_of("weird");
    assert!(other.replicate.is_none() && other.key_rotate.is_none() && other.expired.is_none());
}

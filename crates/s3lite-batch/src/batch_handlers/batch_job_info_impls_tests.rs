//! The record a batch job keeps: its report path, its counters, its clone and the metric it reports.
#![warn(unused_must_use)]
use super::*;
use std::sync::Arc;
use s3lite_time::Timestamp;

fn record(kind: &str) -> BatchJobInfo {
    BatchJobInfo {
        job_id: "job-1".to_string(),
        job_type: kind.to_string(),
        start_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        last_update: Timestamp::from_secs_nanos(1_700_000_600, 0),
        retry_attempts: 2,
        complete: true,
        failed: true,
        bucket: "photos".to_string(),
        object: "a.jpg".to_string(),
        objects: 3,
        delete_markers: 1,
        objects_failed: 2,
        delete_markers_failed: 4,
        bytes_transferred: 30,
        bytes_failed: 40,
        ..Default::default()
    }
}

#[test]
fn the_report_of_a_job_is_named_after_its_kind_under_the_reports_prefix() {
    assert_eq!(record("replicate").get_job_report_path().unwrap(), path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_REPL_NAME]));
    assert_eq!(record("keyrotate").get_job_report_path().unwrap(), path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_KEY_ROTATION_NAME]));
    assert_eq!(record("expire").get_job_report_path().unwrap(), path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]));

    let error = record("catalog").get_job_report_path().unwrap_err().to_string();
    assert_eq!(error, "unknown job type: catalog", "a kind the server does not run has no report");
}

#[test]
fn a_clone_carries_the_counters_and_the_reasons_of_the_record() {
    let source = BatchJobInfo {
        version: 7,
        failure_reason: "the submitter is not allowed".to_string(),
        paused_reason: "the pool is stopped".to_string(),
        attempts: 5,
        keys_refused: 6,
        versions_skipped_locked: 8,
        ..record("replicate")
    };
    let copy = source.clone();

    assert_eq!(copy.version, 7);
    assert_eq!(copy.job_id, "job-1");
    assert_eq!(copy.job_type, "replicate");
    assert_eq!((copy.start_time, copy.last_update), (source.start_time, source.last_update));
    assert_eq!((copy.retry_attempts, copy.attempts), (2, 5));
    assert!(copy.complete && copy.failed);
    assert_eq!((copy.bucket.as_str(), copy.object.as_str()), ("photos", "a.jpg"));
    assert_eq!((copy.objects, copy.delete_markers, copy.objects_failed, copy.delete_markers_failed), (3, 1, 2, 4));
    assert_eq!((copy.bytes_transferred, copy.bytes_failed), (30, 40));
    assert_eq!((copy.keys_refused, copy.versions_skipped_locked), (6, 8));
    assert_eq!(copy.failure_reason, "the submitter is not allowed");
    assert_eq!(copy.paused_reason, "the pool is stopped");
    assert!(!Arc::ptr_eq(&copy.mu, &source.mu), "the clone is read on its own lock, not the one of the running job");
}

#[test]
fn every_item_of_an_attempt_counts_in_exactly_one_counter() {
    let mut info = BatchJobInfo::default();

    info.count_item(10, true, true);
    assert_eq!((info.attempts, info.delete_markers), (1, 1));

    info.count_item(20, false, true);
    assert_eq!((info.objects, info.bytes_transferred), (1, 20));

    info.count_item(7, true, false);
    assert_eq!((info.delete_markers_failed, info.bytes_failed), (1, 0), "a failed delete marker has no bytes");

    info.count_item(30, false, false);
    assert_eq!((info.objects_failed, info.bytes_failed), (1, 30));

    assert_eq!(info.attempts, 4);
    assert_eq!((info.objects, info.delete_markers), (1, 1), "a delete marker never counts among the objects");
}

#[test]
fn an_expire_run_failed_when_a_version_it_matched_was_left_behind() {
    assert!(!BatchJobInfo::default().expire_failures());
    assert!(BatchJobInfo { objects_failed: 1, ..Default::default() }.expire_failures());
    assert!(BatchJobInfo { delete_markers_failed: 1, ..Default::default() }.expire_failures());
    assert!(!BatchJobInfo { objects: 9, delete_markers: 9, ..Default::default() }.expire_failures());
}

#[test]
fn the_record_follows_the_last_version_a_replication_wrote() {
    let mut info = BatchJobInfo::default();

    info.track_current_bucket_object("photos", &ObjectInfo { name: "a.jpg".to_string(), size: 10, ..Default::default() }, true);
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.jpg"));
    assert_eq!((info.objects, info.bytes_transferred), (1, 10));

    info.track_current_bucket_object("other", &ObjectInfo { name: "b.jpg".to_string(), size: 5, ..Default::default() }, false);
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.jpg"), "a version that failed does not move the cursor");
    assert_eq!((info.objects_failed, info.bytes_failed), (1, 5));

    info.track_current_bucket_object("other", &ObjectInfo { name: "c.jpg".to_string(), delete_marker: true, ..Default::default() }, true);
    assert_eq!((info.delete_markers, info.object.as_str()), (1, "c.jpg"));
    assert_eq!(info.bucket, "other");
}

#[test]
fn a_retry_of_a_replication_empties_the_counters_of_the_attempt_before_it() {
    let mut info = BatchJobInfo { keys_refused: 3, attempts: 9, ..record("replicate") };
    info.reset_replication_attempt();

    assert!(!info.complete && !info.failed, "the attempt is running again");
    assert_eq!(info.bucket.clone() + &info.object, "", "the walk starts again from the top of the bucket");
    for value in [info.objects, info.delete_markers, info.objects_failed, info.delete_markers_failed, info.bytes_transferred, info.bytes_failed, info.versions_skipped_locked] {
        assert_eq!(value, 0);
    }
    assert_eq!((info.attempts, info.retry_attempts, info.keys_refused), (9, 2, 3), "the counters of the job itself are not the counters of an attempt");
}

#[test]
fn the_metric_of_a_replicate_job_carries_its_counters() {
    let metric = record("replicate").metric();
    assert_eq!((metric.job_id.as_str(), metric.job_type.as_str()), ("job-1", "replicate"));
    assert_eq!((metric.start_time, metric.last_update, metric.retry_attempts), (Timestamp::from_secs_nanos(1_700_000_000, 0), Timestamp::from_secs_nanos(1_700_000_600, 0), 2));
    assert!(metric.complete && metric.failed);

    let info = metric.replicate.expect("a replicate job reports its replicate counters");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.jpg"));
    assert_eq!((info.objects, info.delete_markers, info.objects_failed, info.delete_markers_failed), (3, 1, 2, 4));
    assert_eq!((info.bytes_transferred, info.bytes_failed), (30, 40));
    assert!(metric.key_rotate.is_none() && metric.expired.is_none());
}

#[test]
fn the_metric_of_a_key_rotation_carries_only_the_counters_of_a_rotation() {
    let info = record("keyrotate").metric().key_rotate.expect("a rotation reports its rotation counters");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.jpg"));
    assert_eq!((info.objects, info.objects_failed), (3, 2));
}

#[test]
fn the_metric_of_an_expire_job_carries_the_counters_of_an_expiration() {
    let info = record("expire").metric().expired.expect("an expire job reports its expiration counters");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), ("photos", "a.jpg"));
    assert_eq!((info.objects, info.delete_markers, info.objects_failed, info.delete_markers_failed), (3, 1, 2, 4));
}

#[test]
fn the_metric_of_a_job_of_no_known_kind_carries_no_counters() {
    let metric = record("catalog").metric();
    assert_eq!(metric.job_type, "catalog");
    assert!(metric.replicate.is_none() && metric.key_rotate.is_none() && metric.expired.is_none());
}

// The same record as a file in the meta volume: what a run persists and what the next one reads back.
use crate::batch_objects_tests::BatchObjects;
use crate::{BatchJobExpire, BatchJobSubmitter};

fn expire_request() -> BatchJobRequest {
    BatchJobRequest { id: "job-1".to_string(), expire: Some(BatchJobExpire::default()), ..Default::default() }
}

fn expire_record() -> BatchJobInfo {
    record(admin_types::BATCH_JOB_EXPIRE.0)
}

#[tokio::test]
async fn a_job_that_never_ran_starts_at_the_first_version_of_its_kind() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.version = 0;

    info.load_or_init(&ctx, &store, &expire_request()).await.expect("a job with no report yet is not an error");
    assert_eq!(info.version, 1, "it starts at the first progress version of its kind");
    assert_eq!(info.job_id, "job-1", "and the record it holds is untouched");
}

#[tokio::test]
async fn the_report_a_run_writes_reads_back_as_the_same_counters() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();

    info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect("the run persists its record");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    assert_eq!(path, path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]));
    assert!(store.documents.lock().unwrap().contains_key(&path), "the report is in the meta volume");

    let mut read_back = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() };
    read_back.load_by_path(&ctx, &store, &path).await.expect("the report reads back");
    assert_eq!(read_back.job_id, "job-1");
    assert_eq!(read_back.version, 1, "the progress version of the record is the one the writer set");
    assert_eq!((read_back.objects, read_back.delete_markers, read_back.objects_failed, read_back.delete_markers_failed), (3, 1, 2, 4));
    assert_eq!((read_back.bytes_transferred, read_back.bytes_failed), (30, 40));
    assert_eq!(read_back.bucket, "photos");
    assert!(read_back.complete && read_back.failed, "the outcome flags survive the round trip");
}

#[tokio::test]
async fn a_report_written_a_moment_ago_is_not_written_again() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.last_update = utc_now();

    info.update_after(&ctx, &store, Duration::from_secs(60), &expire_request()).await.expect("below the threshold the write is skipped");
    assert!(store.documents.lock().unwrap().is_empty(), "nothing reached the store");
}

#[tokio::test]
async fn a_job_of_a_kind_the_server_does_not_run_has_no_report_to_persist() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();

    let error = info.update_after(&ctx, &store, Duration::ZERO, &BatchJobRequest::default()).await.expect_err("an unknown kind has no report layout");
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    assert!(store.documents.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_report_of_a_job_with_a_submitter_carries_the_authorized_version() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    let mut job = expire_request();
    job.submitter = Some(Arc::new(BatchJobSubmitter { version: 1, type_: "user".to_string(), access_key: "AKIALICE".to_string(), parent_user: "alice".to_string(), ..Default::default() }));

    info.update_after(&ctx, &store, Duration::ZERO, &job).await.expect("an authorized job persists its record too");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    let data = store.documents.lock().unwrap()[&path].clone();
    assert_eq!(u16::from_le_bytes([data[2], data[3]]), BATCH_AUTHORIZED_REPORT_VERSION, "the header says the job acted as a submitter");

    let mut read_back = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() };
    read_back.load_by_path(&ctx, &store, &path).await.expect("the authorized version is accepted by the reader");
    assert_eq!(read_back.job_id, "job-1");
}

#[tokio::test]
async fn a_report_of_another_format_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect("the report is written");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");

    let mut data = store.documents.lock().unwrap()[&path].clone();
    data[..2].copy_from_slice(&9u16.to_le_bytes());
    store.documents.lock().unwrap().insert(path.clone(), data);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("a format the server does not know");
    assert!(error.to_string().contains("unknown format: 9"), "{error}");
}

#[tokio::test]
async fn a_report_of_another_version_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect("the report is written");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");

    let mut data = store.documents.lock().unwrap()[&path].clone();
    data[2..4].copy_from_slice(&7u16.to_le_bytes());
    store.documents.lock().unwrap().insert(path.clone(), data);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("neither the version of the kind nor the authorized one");
    assert!(error.to_string().contains("unknown version: 7"), "{error}");
}

#[tokio::test]
async fn a_report_that_holds_nothing_beyond_its_header_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);
    store.documents.lock().unwrap().insert(path.clone(), vec![1, 0, 1, 0]);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("a header with no record behind it");
    assert_eq!(error.to_string(), "expire: no data");
}

#[tokio::test]
async fn a_record_of_a_progress_version_the_server_does_not_read_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);
    let body = BatchJobInfo { version: 0, job_id: "job-1".to_string(), job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.encode_msg(Vec::new());
    let mut data: Vec<u8> = 1u16.to_le_bytes().to_vec();
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&body);
    store.documents.lock().unwrap().insert(path.clone(), data);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("the record is of a version nobody writes");
    assert!(error.to_string().contains("unexpected batch expire meta version: 0"), "{error}");
}

#[tokio::test]
async fn a_missing_report_is_no_such_job_and_only_then_is_the_record_initialised() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);

    let error = expire_record().load(&ctx, &store, &expire_request()).await.expect_err("no report was ever written");
    assert!(s3lite_errkit::has(&error, &BatchError::NoSuchJob));

    store.bad_reads.lock().unwrap().insert(path);
    let error = expire_record().load_or_init(&ctx, &store, &expire_request()).await.expect_err("the store could not answer");
    assert_eq!(error.to_string(), "metadata read failed", "an outage is not treated as a job that never ran");
}

#[tokio::test]
async fn a_path_that_is_not_a_batch_report_is_refused_before_any_read() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();

    let error = expire_record().load_by_path(&ctx, &store, "batch-jobs/reports/job-1/notes.txt").await.expect_err("no job kind writes that file");
    assert_eq!(error.to_string(), "no supported batch job request specified");
    assert!(store.reads.lock().unwrap().is_empty(), "the store was not asked at all");
}

// The server debug switch is read once per process, so both of its values are exercised by running this test again as a child.
const DEBUG_CHILD: &str = "S3LITE_BATCH_DEBUG_UNIT_CHILD";
const DEBUG_TEST: &str = "batch_handlers::batch_job_info_impls::batch_job_info_impls_tests::the_server_debug_switch_traces_the_report_a_run_persists";

#[tokio::test]
async fn the_server_debug_switch_traces_the_report_a_run_persists() {
    if std::env::var_os(DEBUG_CHILD).is_some() {
        let ctx = Ctx::background();
        let store = BatchObjects::default();
        let mut info = expire_record();
        info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect("the child persists its record");
        return;
    }

    for (mode, expected) in [("off", false), ("on", true)] {
        let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
            .args(["--exact", DEBUG_TEST, "--nocapture"])
            .env(DEBUG_CHILD, "1")
            .env("_S3LITE_SERVER_DEBUG", mode)
            .output()
            .expect("the child could not be run");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && stdout.contains("1 passed"), "debug {mode}: {stdout}\n{stderr}");
        assert_eq!(stderr.contains("persisting info on drive"), expected, "debug {mode}: {stderr}");
    }
}

#[tokio::test]
async fn a_request_that_is_no_kind_of_job_has_no_report_to_load() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();

    let error = expire_record().load(&ctx, &store, &BatchJobRequest::default()).await.expect_err("the request names the report that belongs to the job");

    assert_eq!(error.to_string(), "unknown job type", "the request of no kind names no report: {error}");
    assert!(store.reads.lock().unwrap().is_empty(), "the store is not asked for a report the request cannot name");
}

#[tokio::test]
async fn a_record_of_a_kind_the_server_does_not_run_is_never_persisted() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.job_type = "teleport".to_string();

    let error = info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect_err("the record names a kind with no report file");

    assert!(error.to_string().contains("unknown job type: teleport"), "the kind of the record is what cannot be written: {error}");
    assert!(store.documents.lock().unwrap().is_empty(), "nothing reached the store for a record of an unknown kind");
}

#[tokio::test]
async fn a_report_whose_record_is_not_a_message_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);
    store.documents.lock().unwrap().insert(path.clone(), vec![1, 0, 1, 0, 0xc1, 0xc1, 0xc1]);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("behind the header there is no record at all");

    assert!(!error.to_string().is_empty(), "the decoder says what it could not read: {error}");
    assert!(store.reads.lock().unwrap().len() == 1, "the damaged report was read once: {:?}", store.reads.lock().unwrap());
}

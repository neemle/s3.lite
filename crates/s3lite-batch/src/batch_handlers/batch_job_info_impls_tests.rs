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
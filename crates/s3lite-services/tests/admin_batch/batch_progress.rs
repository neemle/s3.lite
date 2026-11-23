//! The cursor of a batch walk, the counts a job persists with it and the retry rules of unavailable dependencies.
use anyhow::{Error, anyhow};
use s3lite_batch::batch_authz::BatchJobAuthzError;
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_progress::{BatchCounts, batch_canonical_prefixes, batch_resume_after, new_batch_progress};
use s3lite_batch::batch_retry::{
    BatchJobUnavailableError, batch_job_retry_delay, batch_listing_error, batch_unavailable,
    is_batch_job_stopped, is_batch_job_unavailable,
};
use s3lite_replication::bucket_replication::capped;
use s3lite_types::cmd::EndpointsListExt;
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
use std::time::Duration;

fn counts(objects: i64, failed: i64) -> BatchCounts {
    BatchCounts { objects, objects_failed: failed, ..Default::default() }
}

#[test]
fn counts_add_up_field_by_field() {
    let mut total = BatchCounts::default();
    total.add(BatchCounts { objects: 1, objects_failed: 2, delete_markers_failed: 3, versions_skipped: 4, keys_refused: 5 });
    total.add(BatchCounts { objects: 10, objects_failed: 20, delete_markers_failed: 30, versions_skipped: 40, keys_refused: 50 });
    assert_eq!((total.objects, total.objects_failed, total.delete_markers_failed, total.versions_skipped, total.keys_refused), (11, 22, 33, 44, 55));
}

#[test]
fn the_cursor_moves_past_a_key_only_when_all_items_up_to_it_are_done() {
    let mut info = BatchJobInfo::default();
    let progress = new_batch_progress(&mut info, "bucket".to_string());
    let (first, second, third) = (progress.begin(), progress.begin(), progress.begin());
    assert_eq!((first, second, third), (0, 1, 2));

    // the second item is done first: nothing moves, the first is still open
    progress.done(second, "b".to_string(), counts(1, 0));
    assert!(info.object.is_empty());

    // the first item opens key "a"; the second is the next key, so "a" is committed with its counts
    progress.done(first, "a".to_string(), counts(1, 1));
    assert_eq!((info.object.as_str(), info.objects, info.objects_failed), ("a", 1, 1));
}

#[test]
fn counts_become_part_of_the_job_when_the_key_ends() {
    let mut info = BatchJobInfo::default();
    let progress = new_batch_progress(&mut info, "bucket".to_string());
    let items: Vec<u64> = (0..4).map(|_| progress.begin()).collect();
    progress.done(items[0], "a".to_string(), counts(1, 0));
    progress.done(items[1], "a".to_string(), counts(1, 1));
    progress.done(items[2], "b".to_string(), counts(1, 0));
    // key "a" has ended when the first item of "b" is taken in order
    let (object, committed, failed) = (info.object.clone(), info.objects, info.objects_failed);
    assert_eq!((object.as_str(), committed, failed), ("a", 2, 1));
    assert_eq!(info.bucket, "bucket");

    // an unfinished walk keeps the last key open; once every item is done, finish commits it
    progress.finish();
    assert_eq!(info.object, "a", "item 3 is not done, so key b stays open");
    progress.done(items[3], "b".to_string(), counts(1, 0));
    progress.finish();
    assert_eq!((info.object.as_str(), info.objects, info.objects_failed), ("b", 4, 1));

    // nothing left to commit: an empty key changes nothing
    progress.finish();
    assert_eq!(info.objects, 4);
}

#[test]
fn a_walk_without_items_commits_nothing() {
    let mut info = BatchJobInfo::default();
    let progress = new_batch_progress(&mut info, "bucket".to_string());
    progress.finish();
    assert!(info.bucket.is_empty() && info.object.is_empty());
}

#[test]
fn a_removed_or_skipped_version_is_counted_at_once() {
    let mut info = BatchJobInfo::default();
    info.count_removed("bucket", 3, 1);
    info.count_skipped();
    info.count_skipped();
    let metric = info.status_metric();
    assert_eq!((info.bucket.as_str(), info.objects, info.delete_markers), ("bucket", 3, 1));
    assert_eq!(metric.versions_skipped_locked, Some(2));
    assert_eq!(metric.keys_refused, 0);
}

#[test]
fn the_status_reports_why_a_job_failed_or_paused() {
    let mut info = BatchJobInfo { keys_refused: 2, failure_reason: "denied".into(), paused_reason: "waiting".into(), ..Default::default() };
    let metric = info.status_metric();
    assert_eq!((metric.keys_refused, metric.failure_reason.as_str(), metric.paused_reason.as_str()), (2, "denied", "waiting"));
    info.failure_reason.clear();
    assert!(info.status_metric().failure_reason.is_empty());
}

#[test]
fn walk_prefixes_are_ordered_and_a_covered_prefix_is_dropped() {
    assert_eq!(batch_canonical_prefixes(&[]), vec![String::new()]);
    let prefixes: Vec<String> = ["b/c/", "a/", "b/", "a/x", "c"].iter().map(|prefix| prefix.to_string()).collect();
    assert_eq!(batch_canonical_prefixes(&prefixes), vec!["a/".to_string(), "b/".to_string(), "c".to_string()]);
}

#[test]
fn a_resumed_walk_goes_on_with_the_keys_after_the_cursor() {
    assert!(batch_resume_after("", "anything"));
    assert!(batch_resume_after("b", "c"));
    assert!(!batch_resume_after("b", "b"));
    assert!(!batch_resume_after("b", "a"));
}

#[test]
fn an_unavailable_dependency_ends_the_attempt_and_is_not_a_denial() {
    assert!(batch_unavailable("loading", None).is_none());
    let wrapped = batch_unavailable("loading", Some(anyhow!("disk gone"))).unwrap();
    assert!(is_batch_job_unavailable(&wrapped));
    assert!(wrapped.to_string().starts_with("loading: "));
    let again = batch_unavailable("outer", Some(wrapped)).unwrap();
    assert!(again.to_string().starts_with("loading: "), "an error that is unavailable already is kept as it is");
    assert!(!is_batch_job_unavailable(&anyhow!("plain")));
}

#[test]
fn a_denial_and_an_outage_both_stop_the_job_and_nothing_else_does() {
    assert!(is_batch_job_stopped(&Error::new(BatchJobAuthzError { reason: "no".into() })));
    assert!(is_batch_job_stopped(&batch_unavailable("x", Some(anyhow!("y"))).unwrap()));
    assert!(!is_batch_job_stopped(&anyhow!("an ordinary failure")));
}

#[test]
fn a_missing_bucket_is_reported_as_it_is_and_other_listing_errors_are_unavailable() {
    let missing = batch_listing_error(Error::new(BucketNotFound::default())).unwrap();
    assert!(!is_batch_job_unavailable(&missing));
    let other = batch_listing_error(anyhow!("walk failed")).unwrap();
    assert!(is_batch_job_unavailable(&other));
    assert!(other.to_string().starts_with("object listing unavailable: "));
}

#[test]
fn the_retry_delay_grows_with_the_attempts_up_to_a_limit() {
    for _ in 0..50 {
        let first = batch_job_retry_delay(0);
        assert!(first >= Duration::from_secs(15) && first <= Duration::from_secs(45), "{first:?}");
        let capped = batch_job_retry_delay(100);
        assert!(capped >= Duration::from_secs(240) && capped <= Duration::from_secs(720), "{capped:?}");
    }
}

#[test]
fn the_unavailable_error_names_its_reason_and_its_cause() {
    let error = BatchJobUnavailableError { reason: "reading".into(), err: anyhow!("timeout") };
    assert_eq!(error.error(), "reading: timeout");
    assert_eq!(error.to_string(), "reading: timeout");
    assert!(std::error::Error::source(&error).is_some());
}

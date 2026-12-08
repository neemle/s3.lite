//! The walk cursor of a batch job and the counters it commits to the job record.
#![warn(unused_must_use)]
use super::*;
use crate::admin_types;

#[test]
fn the_cursor_counts_a_key_only_when_every_item_of_it_is_done() {
    let job = BatchJobInfoRef::new(BatchJobInfo::default());
    let progress = new_batch_progress(job.clone(), "photos".to_string());

    assert_eq!(progress.begin(), 0, "items are numbered in walk order");
    assert_eq!(progress.begin(), 1);

    progress.done(1, "a/1.jpg".to_string(), BatchCounts { objects: 1, ..Default::default() });
    assert_eq!(job.read().objects, 0, "an item that arrives before the one before it is done waits");
    assert_eq!(progress.mu.lock().pending.len(), 1);

    progress.done(0, "a/1.jpg".to_string(), BatchCounts { objects: 1, versions_skipped: 1, ..Default::default() });
    assert_eq!(job.read().objects, 0, "the counts join the record at the end of the key, not at the end of an item");

    progress.finish();
    assert_eq!(job.read().bucket, "photos");
    assert_eq!(job.read().object, "a/1.jpg");
    assert_eq!(job.read().objects, 2);
    assert_eq!(job.read().versions_skipped_locked, 1);
    assert!(progress.mu.lock().pending.is_empty(), "every item of the walk was committed");
}

#[test]
fn a_new_key_commits_the_counts_of_the_one_before_it() {
    let job = BatchJobInfoRef::new(BatchJobInfo::default());
    let progress = new_batch_progress(job.clone(), "photos".to_string());
    progress.begin();
    progress.begin();

    progress.done(0, "a.jpg".to_string(), BatchCounts { objects: 1, keys_refused: 1, ..Default::default() });
    progress.done(1, "b.jpg".to_string(), BatchCounts { objects_failed: 2, ..Default::default() });
    assert_eq!(job.read().object, "a.jpg", "the cursor moved past the first key");
    assert_eq!(job.read().objects, 1);
    assert_eq!(job.read().keys_refused, 1);
    assert_eq!(job.read().objects_failed, 0, "the second key is not committed yet");

    progress.finish();
    assert_eq!(job.read().object, "b.jpg");
    assert_eq!(job.read().objects_failed, 2);
}

#[test]
fn the_last_key_is_committed_only_when_no_item_is_still_in_progress() {
    let job = BatchJobInfoRef::new(BatchJobInfo::default());
    let progress = new_batch_progress(job.clone(), "photos".to_string());
    progress.begin();
    progress.begin();

    progress.done(0, "a.jpg".to_string(), BatchCounts { objects: 1, ..Default::default() });
    progress.finish();
    assert_eq!(job.read().objects, 0, "an item still out there keeps the cursor where it is");

    progress.done(1, "a.jpg".to_string(), BatchCounts { objects: 1, ..Default::default() });
    progress.finish();
    assert_eq!(job.read().objects, 2);
}

#[test]
fn a_walk_that_never_began_an_item_commits_nothing() {
    let job = BatchJobInfoRef::new(BatchJobInfo::default());
    let progress = new_batch_progress(job.clone(), "photos".to_string());

    progress.finish();
    assert!(job.read().bucket.is_empty() && job.read().object.is_empty(), "there is no key to write into the record");
}

#[test]
fn the_counts_of_a_run_are_added_to_the_ones_of_the_run_before() {
    let mut counts = BatchCounts { objects: 1, objects_failed: 2, delete_markers_failed: 3, versions_skipped: 4, keys_refused: 5 };
    counts.add(BatchCounts { objects: 10, objects_failed: 20, delete_markers_failed: 30, versions_skipped: 40, keys_refused: 50 });
    assert_eq!((counts.objects, counts.objects_failed, counts.delete_markers_failed, counts.versions_skipped, counts.keys_refused), (11, 22, 33, 44, 55));
}

#[test]
fn a_removed_version_is_counted_at_once_and_a_locked_one_as_skipped() {
    let mut job = BatchJobInfo::default();
    job.count_removed("photos", 3, 2);
    job.count_skipped();
    assert_eq!((job.bucket.as_str(), job.objects, job.delete_markers, job.versions_skipped_locked), ("photos", 3, 2, 1));
}

#[test]
fn the_prefixes_of_a_walk_are_ordered_and_the_covered_ones_dropped() {
    assert_eq!(batch_canonical_prefixes(&[]), vec!["".to_string()], "no prefix means the whole bucket");
    assert_eq!(
        batch_canonical_prefixes(&["b/".to_string(), "a/".to_string(), "a/deep/".to_string(), "a/".to_string()]),
        vec!["a/".to_string(), "b/".to_string()],
        "the walk visits every key once, in one ascending order"
    );
}

#[test]
fn a_resumed_walk_starts_after_the_cursor_of_the_run_before() {
    assert!(batch_resume_after("", "any/key"), "a job that never wrote a cursor runs from the first key");
    assert!(batch_resume_after("a.jpg", "b.jpg"));
    assert!(!batch_resume_after("b.jpg", "a.jpg"), "the cursor key is done, even when the walk returns it again");
    assert!(!batch_resume_after("b.jpg", "b.jpg"));
}

#[test]
fn the_status_of_a_job_carries_its_counters_and_its_reasons() {
    let job = BatchJobInfo {
        job_id: "job-1".to_string(),
        job_type: admin_types::BATCH_JOB_EXPIRE.to_string(),
        versions_skipped_locked: 3,
        keys_refused: 2,
        paused_reason: "the identity layer was unavailable".to_string(),
        ..Default::default()
    };
    let status = job.status_metric();
    assert_eq!(status.versions_skipped_locked, Some(3));
    assert_eq!(status.keys_refused, 2);
    assert_eq!(status.paused_reason, "the identity layer was unavailable");
    assert_eq!(status.job_metric.job_id, "job-1");
    assert!(status.job_metric.expired.is_some(), "an expire job reports its expiration counters");
}
use super::new_healing_tracker;

#[test]
fn healing_a_fresh_retry_resumes_without_the_previous_attempts_skip_counts() {
    let mut tracker = new_healing_tracker();
    tracker.update_progress(false, true, 4096);
    tracker.bucket_done("completed-bucket");
    tracker.update_progress(false, false, 1024);
    tracker.retry_attempts = 1;

    tracker.reset_healing();
    tracker.resume();

    assert_eq!((tracker.items_skipped, tracker.bytes_skipped), (0, 0));
    assert_eq!(tracker.items_failed, 0);
    assert!(tracker.healed_buckets.is_empty());
    assert_eq!(tracker.retry_attempts, 1);
}

#[test]
fn a_tracker_keeps_its_figures_through_a_progress_and_refuses_a_progress_with_a_time_that_is_no_time() {
    use s3lite_stored_model::{HealRecordError, StoredInstant};
    let mut tracker = new_healing_tracker();
    tracker.update_progress(true, false, 4096);
    tracker.bucket_done("photos");
    tracker.heal_id = "replace".to_string();
    let progress = tracker.progress();
    assert_eq!((progress.items_healed, progress.bytes_done, progress.heal_id.as_str()), (1, 4096, "replace"));
    assert_eq!(progress.healed_buckets, vec!["photos".to_string()]);
    let mut restored = new_healing_tracker();
    restored.restore_progress(progress.clone()).unwrap();
    assert_eq!(restored.progress(), progress);
    let invalid = StoredInstant { seconds: 0, nanos: u32::MAX };
    let early = s3lite_stored_model::HealProgress { started: invalid, ..progress.clone() };
    assert_eq!(restored.restore_progress(early), Err(HealRecordError::InvalidInstant(invalid)));
    let broken = s3lite_stored_model::HealProgress { last_update: invalid, ..progress };
    assert_eq!(restored.restore_progress(broken), Err(HealRecordError::InvalidInstant(invalid)));
}

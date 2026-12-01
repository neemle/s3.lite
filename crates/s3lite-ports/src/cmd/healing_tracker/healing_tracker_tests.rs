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

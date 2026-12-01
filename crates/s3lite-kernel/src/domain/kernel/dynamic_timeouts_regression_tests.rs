use super::{new_dynamic_timeout, DYNAMIC_TIMEOUT_LOG_SIZE, MAX_DURATION};
use std::time::Duration;

#[test]
fn a_report_delayed_before_recording_still_counts_toward_its_sample_window() {
    let timeout = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(1));

    timeout.log_entry_with(MAX_DURATION, || {
        // Other lock attempts finish while the first failure is waiting to record its result.
        for _ in 0..5 {
            timeout.log_failure();
        }
        for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE - 6 {
            timeout.log_success(Duration::from_secs(1));
        }
        assert_eq!(timeout.timeout(), Duration::from_secs(10));
        timeout.log.lock()
    });

    // Six timeouts out of 16 exceed the threshold for increasing the lock timeout.
    assert_eq!(timeout.timeout(), Duration::from_millis(12_500));
}

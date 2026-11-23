use s3lite_kernel::domain::kernel::dynamic_timeouts::*;
use std::io::Error as IoError;
use anyhow::anyhow;
use s3lite_kernel::internal::net::{NetDevLine, get_interface_net_stats};
use s3lite_kernel::pkg::os;
use s3lite_kernel::pkg::sync::errgroup;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn dynamic_timeout_shrinks_towards_the_slowest_success_and_respects_the_minimum() {
    let dynamic_timeout = new_dynamic_timeout(Duration::from_secs(100), Duration::from_secs(10));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        dynamic_timeout.log_success(Duration::from_secs(4));
    }
    // max 4s * 1.25 = 5s; the new timeout is the midpoint of 5s and 100s, 52.5s
    assert_eq!(dynamic_timeout.timeout(), Duration::from_millis(52_500));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        dynamic_timeout.log_success(Duration::from_millis(1));
    }
    assert!(dynamic_timeout.timeout() < Duration::from_millis(52_500));
    for _ in 0..(40 * DYNAMIC_TIMEOUT_LOG_SIZE) {
        dynamic_timeout.log_success(Duration::from_millis(1));
    }
    assert_eq!(dynamic_timeout.timeout(), Duration::from_secs(10), "never below the minimum");
    // the minimum also lifts a timeout that growth would leave too small
    let dynamic_timeout = new_dynamic_timeout(Duration::from_secs(2), Duration::from_secs(2));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        dynamic_timeout.log_success(Duration::from_millis(1));
    }
    assert_eq!(dynamic_timeout.timeout(), Duration::from_secs(2));
}

#[test]
fn dynamic_timeout_in_between_failure_rates_keep_the_timeout() {
    let dynamic_timeout = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(1));
    // 3 failures of 16 = 18.75%: between the 10% and 33% thresholds
    for _ in 0..3 {
        dynamic_timeout.log_failure();
    }
    for _ in 0..(DYNAMIC_TIMEOUT_LOG_SIZE - 3) {
        dynamic_timeout.log_success(Duration::from_secs(1));
    }
    assert_eq!(dynamic_timeout.timeout(), Duration::from_secs(10));
}

#[test]
fn dynamic_timeout_ignores_negative_entries_and_overflowing_logs() {
    let dynamic_timeout = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(10));
    dynamic_timeout.log_entry(-5);
    assert_eq!(dynamic_timeout.entries.load(std::sync::atomic::Ordering::SeqCst), 0);
    // entries beyond the log size (racing loggers) are dropped without panicking
    dynamic_timeout.entries.store(DYNAMIC_TIMEOUT_LOG_SIZE as i64, std::sync::atomic::Ordering::SeqCst);
    dynamic_timeout.log_entry(1);
    assert_eq!(dynamic_timeout.timeout(), Duration::from_secs(10));
}

#[test]
fn dynamic_timeout_growth_is_raised_to_the_minimum() {
    let dynamic_timeout = new_dynamic_timeout(Duration::from_secs(10), Duration::from_secs(5));
    dynamic_timeout.timeout.store(1, std::sync::atomic::Ordering::SeqCst); // below the minimum, e.g. set externally
    dynamic_timeout.adjust([MAX_DURATION; DYNAMIC_TIMEOUT_LOG_SIZE]);
    assert_eq!(dynamic_timeout.timeout(), Duration::from_secs(5));
}

#[test]
fn dynamic_timeout_adjust_directly() {
    let dynamic_timeout = new_dynamic_timeout(Duration::from_secs(10), Duration::from_nanos(1));
    let mut entries = [MAX_DURATION; DYNAMIC_TIMEOUT_LOG_SIZE];
    dynamic_timeout.adjust(entries);
    assert_eq!(dynamic_timeout.timeout(), Duration::from_millis(12_500));
    entries = [0; DYNAMIC_TIMEOUT_LOG_SIZE];
    dynamic_timeout.adjust(entries);
    assert!(dynamic_timeout.timeout() < Duration::from_millis(12_500), "all-zero successes pull it down");
    assert_eq!(DYNAMIC_TIMEOUT_INCREASE_THRESHOLD_PCT, 0.33);
    assert_eq!(DYNAMIC_TIMEOUT_DECREASE_THRESHOLD_PCT, 0.10);
}

#[test]
fn dynamic_timeout_keeps_a_timeout_that_is_already_below_the_slowest_success() {
    let dynamic_timeout = new_dynamic_timeout(Duration::from_secs(1), Duration::from_millis(1));
    for _ in 0..DYNAMIC_TIMEOUT_LOG_SIZE {
        dynamic_timeout.log_success(Duration::from_secs(10));
    }
    assert_eq!(dynamic_timeout.timeout(), Duration::from_secs(1), "no decrease when successes are slower than the timeout");
}

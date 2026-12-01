use super::{LogOnceType, unwrap_errs};
use anyhow::anyhow;
use std::time::{Duration, Instant};

#[test]
fn a_replacement_error_is_deduplicated_until_text_changes_again() {
    let errors = LogOnceType { id_map: Default::default() };
    let refused = anyhow!("could not reach the audit target");
    let expired = anyhow!("the audit target certificate expired");
    let target = "archive-audit";

    assert!(errors.is_new_error(&refused, target));
    assert!(!errors.is_new_error(&refused, target));
    assert!(errors.is_new_error(&expired, target));
    assert!(!errors.is_new_error(&expired, target));
    assert!(errors.is_new_error(&refused, target));
}

#[test]
fn the_log_once_map_eventually_accepts_the_same_error_again() {
    let (errors, cleanup) = LogOnceType::start(Duration::from_millis(10));
    assert!(errors.is_new_error(&anyhow!("audit service unavailable"), "audit"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !errors.id_map.lock().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    let eligible_again = errors.is_new_error(&anyhow!("audit service unavailable"), "audit");
    drop(errors);
    cleanup.join().unwrap();

    assert!(eligible_again);
}

#[test]
fn deeply_wrapped_errors_are_grouped_by_the_same_inner_message() {
    let error = anyhow!("driver error")
        .context("connect failed")
        .context("write failed")
        .context("request failed");

    assert_eq!(unwrap_errs(&error), "connect failed");
    assert_eq!(unwrap_errs(&anyhow!("driver error").context("connect failed")), "connect failed");
}

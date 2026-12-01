use super::{Granted, check_failed_unlocks, check_quorum_locked, log_to, retry_interval_from_env, with_timeout};
use crate::backoff_wait;
use rand::{SeedableRng, rngs::StdRng};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[test]
fn trace_writes_only_when_enabled() {
    let mut logs = Vec::new();
    log_to(false, &mut logs, "disabled\n".to_owned());
    log_to(true, &mut logs, "acquired key\n".to_owned());
    assert_eq!(logs, b"acquired key\n");
}

#[test]
fn read_unlock_requires_more_than_half_when_the_set_is_even() {
    let held = ["writer", "", "writer", ""].map(str::to_owned);
    assert!(check_quorum_locked(&held, 2));
    assert!(!check_quorum_locked(&held, 3));
    assert!(check_failed_unlocks(&held, 2));
    assert!(!check_failed_unlocks(&held[1..], 2));
    assert!(check_failed_unlocks(&held, 1));
    assert!(!Granted::default().is_locked());
}

#[test]
fn parses_retry_interval_in_milliseconds_and_falls_back_when_unset() {
    assert_eq!(retry_interval_from_env(""), Duration::from_millis(250));
    assert_eq!(retry_interval_from_env("71"), Duration::from_millis(71));
    assert!(std::panic::catch_unwind(|| retry_interval_from_env("0.5")).is_err());
}

#[test]
fn backoff_jitters_within_the_requested_cap() {
    let mut seeded = StdRng::seed_from_u64(19);
    let min = Duration::from_millis(30);
    let unit = Duration::from_millis(20);
    let max = Duration::from_millis(60);
    let backoff = backoff_wait(min, unit, max);
    assert!(backoff(&mut seeded, 1) <= min + unit);
    assert!(backoff(&mut seeded, 400) <= max);
    assert!(std::panic::catch_unwind(|| backoff_wait(min, Duration::from_hours(2), max)).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_timeout_cancels_only_its_child_and_supports_early_cleanup() {
    let parent = CancellationToken::new();
    let (deadline, deadline_guard) = with_timeout(&parent, Duration::from_secs(1));
    let started = Instant::now();
    deadline.cancelled().await;
    assert_eq!(started.elapsed(), Duration::from_secs(1));
    assert!(!parent.is_cancelled());
    drop(deadline_guard);

    let (explicit, guard) = with_timeout(&parent, Duration::from_secs(10));
    guard.call();
    assert!(explicit.is_cancelled());
    let (dropped, guard) = with_timeout(&parent, Duration::from_secs(10));
    drop(guard);
    assert!(dropped.is_cancelled());
    let (inherited, _guard) = with_timeout(&parent, Duration::from_secs(10));
    parent.cancel();
    assert!(inherited.is_cancelled());
}

//! Small public helpers: backoff schedule, timeout contexts, constants, tracing switch.
use crate::common::{advance, token};
use s3lite_dsync::{
    DEFAULT_TIMEOUTS, DRW_MUTEX_ACQUIRE_TIMEOUT, DRW_MUTEX_FORCE_UNLOCK_CALL_TIMEOUT,
    DRW_MUTEX_INFINITE, DRW_MUTEX_REFRESH_CALL_TIMEOUT, DRW_MUTEX_REFRESH_INTERVAL,
    DRW_MUTEX_UNLOCK_CALL_TIMEOUT, DSYNC_LOG, Error, LOCK_RETRY_BACK_OFF, LOCK_RETRY_MIN_INTERVAL,
    Options, Result, Timeouts, backoff_wait, log, log_to, retry_interval_from_env, with_timeout,
};
use rand::rngs::StdRng;
use rand::SeedableRng;
use std::time::Duration;

const MS: fn(u64) -> Duration = Duration::from_millis;

/// A generator that always draws the same value (what rand's removed `StepRng::new(v, 0)` did).
struct ConstRng(u64);

impl rand::TryRng for ConstRng {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        Ok(self.0 as u32)
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        Ok(self.0)
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Self::Error> {
        for chunk in dest.chunks_mut(8) {
            chunk.copy_from_slice(&self.0.to_le_bytes()[..chunk.len()]);
        }
        Ok(())
    }
}

#[test]
fn backoff_grows_linearly_and_is_capped() {
    let f = backoff_wait(MS(100), MS(50), MS(1000));
    let mut zero = ConstRng(0); // a random draw of exactly 0: no reduction
    assert_eq!(f(&mut zero, 0), MS(100));
    assert_eq!(f(&mut zero, 3), MS(250));
    assert_eq!(f(&mut zero, 18), MS(1000));
    assert_eq!(f(&mut zero, 10_000), MS(1000), "capped at the maximum");
}

#[test]
fn backoff_subtracts_a_random_share_of_the_delay() {
    let f = backoff_wait(MS(100), MS(50), MS(1000));
    let mut top = ConstRng(u64::MAX); // a draw just below 1: almost everything is subtracted
    let data = f(&mut top, 0);
    assert!(data <= Duration::from_nanos(2), "left {data:?}");
    let mut real = StdRng::seed_from_u64(42);
    for attempt in 0..50 {
        let data = f(&mut real, attempt);
        assert!(data <= MS(1000) && data <= MS(100 + 50 * attempt as u64), "attempt {attempt}: {data:?}");
    }
}

#[test]
fn the_process_wide_retry_settings_follow_the_environment() {
    let env = std::env::var("_S3LITE_LOCK_RETRY_INTERVAL").unwrap_or_default();
    assert_eq!(*LOCK_RETRY_MIN_INTERVAL, retry_interval_from_env(&env));
    let mut zero = ConstRng(0);
    assert_eq!((*LOCK_RETRY_BACK_OFF)(&mut zero, 0), *LOCK_RETRY_MIN_INTERVAL);
    assert_eq!(*DSYNC_LOG, std::env::var("_S3LITE_DSYNC_TRACE").as_deref() == Ok("1"));
}

#[test]
fn retry_interval_comes_from_milliseconds() {
    assert_eq!(retry_interval_from_env(""), MS(250), "default");
    assert_eq!(retry_interval_from_env("40"), MS(40));
    assert_eq!(retry_interval_from_env("0"), Duration::ZERO);
}

#[test]
fn tracing_writes_only_when_enabled() {
    let mut out = Vec::new();
    log_to(false, &mut out, "hidden\n".to_string());
    assert!(out.is_empty());
    log_to(true, &mut out, "dsync: shown\n".to_string());
    assert_eq!(String::from_utf8(out).unwrap(), "dsync: shown\n");
    log("goes to stdout only when _S3LITE_DSYNC_TRACE=1\n".to_string());
}

#[tokio::test(start_paused = true)]
async fn with_timeout_cancels_the_child_when_the_deadline_passes() {
    let parent = token();
    let (child, _guard) = with_timeout(&parent, Duration::from_secs(1));
    assert!(!child.is_cancelled());
    advance(2).await;
    assert!(child.is_cancelled(), "the deadline cancelled it");
    assert!(!parent.is_cancelled(), "the parent is untouched");
}

#[tokio::test(start_paused = true)]
async fn with_timeout_follows_the_parent_and_the_cancel_func() {
    let parent = token();
    let (child, _guard) = with_timeout(&parent, Duration::from_secs(100));
    parent.cancel();
    assert!(child.is_cancelled(), "cancelling the parent cancels the child");
    let (c2, f2) = with_timeout(&token(), Duration::from_secs(100));
    f2.call();
    assert!(c2.is_cancelled(), "CancelFunc::call cancels");
    let (c3, f3) = with_timeout(&token(), Duration::from_secs(100));
    drop(f3);
    assert!(c3.is_cancelled(), "dropping the CancelFunc cancels (Go: defer cancel())");
    advance(1).await; // the sleeping helper tasks end through their cancelled arm
}

#[test]
fn defaults_match_the_documented_timeouts() {
    assert_documented_timeout_constants();
    assert_default_timeouts_and_zero_values();
}

fn assert_documented_timeout_constants() {
    assert_eq!(DRW_MUTEX_ACQUIRE_TIMEOUT, Duration::from_secs(1));
    assert_eq!(DRW_MUTEX_REFRESH_CALL_TIMEOUT, Duration::from_secs(5));
    assert_eq!(DRW_MUTEX_UNLOCK_CALL_TIMEOUT, Duration::from_secs(30));
    assert_eq!(DRW_MUTEX_FORCE_UNLOCK_CALL_TIMEOUT, Duration::from_secs(30));
    assert_eq!(DRW_MUTEX_REFRESH_INTERVAL, Duration::from_secs(10));
    assert_eq!(DRW_MUTEX_INFINITE.as_nanos(), i64::MAX as u128);
}

fn assert_default_timeouts_and_zero_values() {
    assert_eq!(DEFAULT_TIMEOUTS.acquire, DRW_MUTEX_ACQUIRE_TIMEOUT);
    assert_eq!(DEFAULT_TIMEOUTS.refresh_call, DRW_MUTEX_REFRESH_CALL_TIMEOUT);
    assert_eq!(DEFAULT_TIMEOUTS.unlock_call, DRW_MUTEX_UNLOCK_CALL_TIMEOUT);
    assert_eq!(DEFAULT_TIMEOUTS.force_unlock_call, DRW_MUTEX_FORCE_UNLOCK_CALL_TIMEOUT);
    let (timeouts, options) = (Timeouts::default(), Options::default());
    assert_eq!((timeouts.acquire, timeouts.unlock_call, options.timeout, options.retry_interval), (Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO));
}

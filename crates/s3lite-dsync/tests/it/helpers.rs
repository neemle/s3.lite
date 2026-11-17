//! Small public helpers: backoff schedule, locked random source, timeout contexts, constants, tracing switch.
use crate::common::*;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use s3lite_dsync::*;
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
    let f = backoffWait(MS(100), MS(50), MS(1000));
    let mut zero = ConstRng(0); // a random draw of exactly 0: no reduction
    assert_eq!(f(&mut zero, 0), MS(100));
    assert_eq!(f(&mut zero, 3), MS(250));
    assert_eq!(f(&mut zero, 18), MS(1000));
    assert_eq!(f(&mut zero, 10_000), MS(1000), "capped at the maximum");
}

#[test]
fn backoff_subtracts_a_random_share_of_the_delay() {
    let f = backoffWait(MS(100), MS(50), MS(1000));
    let mut top = ConstRng(u64::MAX); // a draw just below 1: almost everything is subtracted
    let d = f(&mut top, 0);
    assert!(d <= Duration::from_nanos(2), "left {d:?}");
    let mut real = StdRng::seed_from_u64(42);
    for attempt in 0..50 {
        let d = f(&mut real, attempt);
        assert!(d <= MS(1000) && d <= MS(100 + 50 * attempt as u64), "attempt {attempt}: {d:?}");
    }
}

#[test]
fn the_process_wide_retry_settings_follow_the_environment() {
    let env = std::env::var("_S3LITE_LOCK_RETRY_INTERVAL").unwrap_or_default();
    assert_eq!(*lockRetryMinInterval, retryIntervalFromEnv(&env));
    let mut zero = ConstRng(0);
    assert_eq!((*lockRetryBackOff)(&mut zero, 0), *lockRetryMinInterval);
    assert_eq!(*dsyncLog, std::env::var("_S3LITE_DSYNC_TRACE").as_deref() == Ok("1"));
}

#[test]
fn retry_interval_comes_from_milliseconds() {
    assert_eq!(retryIntervalFromEnv(""), MS(250), "default");
    assert_eq!(retryIntervalFromEnv("40"), MS(40));
    assert_eq!(retryIntervalFromEnv("0"), Duration::ZERO);
}

#[test]
fn tracing_writes_only_when_enabled() {
    let mut out = Vec::new();
    logTo(false, &mut out, "hidden\n".to_string());
    assert!(out.is_empty());
    logTo(true, &mut out, "dsync: shown\n".to_string());
    assert_eq!(String::from_utf8(out).unwrap(), "dsync: shown\n");
    log("goes to stdout only when _S3LITE_DSYNC_TRACE=1\n".to_string());
}

#[test]
fn the_locked_source_is_deterministic_per_seed() {
    let src = lockedRandSource::new(7);
    let first: Vec<i64> = (0..4).map(|_| src.Int63()).collect();
    assert!(first.iter().all(|v| *v >= 0), "Int63 is non-negative");
    src.Seed(7);
    let again: Vec<i64> = (0..4).map(|_| src.Int63()).collect();
    assert_eq!(first, again, "reseeding restarts the sequence");
    let fresh = lockedRandSource::new(7);
    assert_eq!(first, (0..4).map(|_| fresh.Int63()).collect::<Vec<_>>(), "same seed, same stream");
    src.Seed(8);
    assert_ne!(src.Int63(), first[0], "a different seed gives a different stream");
}

#[test]
fn the_locked_source_implements_rngcore_over_the_same_stream() {
    let src = lockedRandSource::new(9);
    let mut reference = StdRng::seed_from_u64(9);
    let x = reference.next_u64();
    let mut r = &src;
    assert_eq!(r.next_u64(), x);
    src.Seed(9);
    assert_eq!(src.Int63(), (x >> 1) as i64);
    src.Seed(9);
    assert_eq!(r.next_u32(), (((x >> 1) as i64) >> 31) as u32);
    let (mut a, mut b) = ([0u8; 8], [0u8; 8]);
    src.Seed(9);
    r.fill_bytes(&mut a);
    src.Seed(9);
    r.fill_bytes(&mut b);
    assert_eq!(a, b);
    assert_eq!(u64::from_le_bytes(a), x, "fill_bytes consumes the same stream");
}

#[tokio::test(start_paused = true)]
async fn with_timeout_cancels_the_child_when_the_deadline_passes() {
    let parent = token();
    let (child, _guard) = WithTimeout(&parent, Duration::from_secs(1));
    assert!(!child.is_cancelled());
    advance(2).await;
    assert!(child.is_cancelled(), "the deadline cancelled it");
    assert!(!parent.is_cancelled(), "the parent is untouched");
}

#[tokio::test(start_paused = true)]
async fn with_timeout_follows_the_parent_and_the_cancel_func() {
    let parent = token();
    let (child, _guard) = WithTimeout(&parent, Duration::from_secs(100));
    parent.cancel();
    assert!(child.is_cancelled(), "cancelling the parent cancels the child");
    let (c2, f2) = WithTimeout(&token(), Duration::from_secs(100));
    f2.call();
    assert!(c2.is_cancelled(), "CancelFunc::call cancels");
    let (c3, f3) = WithTimeout(&token(), Duration::from_secs(100));
    drop(f3);
    assert!(c3.is_cancelled(), "dropping the CancelFunc cancels (Go: defer cancel())");
    advance(1).await; // the sleeping helper tasks end through their cancelled arm
}

#[test]
fn defaults_match_the_documented_timeouts() {
    assert_eq!(drwMutexAcquireTimeout, Duration::from_secs(1));
    assert_eq!(drwMutexRefreshCallTimeout, Duration::from_secs(5));
    assert_eq!(drwMutexUnlockCallTimeout, Duration::from_secs(30));
    assert_eq!(drwMutexForceUnlockCallTimeout, Duration::from_secs(30));
    assert_eq!(drwMutexRefreshInterval, Duration::from_secs(10));
    assert_eq!(drwMutexInfinite.as_nanos(), i64::MAX as u128);
    assert_eq!(DefaultTimeouts.Acquire, drwMutexAcquireTimeout);
    assert_eq!(DefaultTimeouts.RefreshCall, drwMutexRefreshCallTimeout);
    assert_eq!(DefaultTimeouts.UnlockCall, drwMutexUnlockCallTimeout);
    assert_eq!(DefaultTimeouts.ForceUnlockCall, drwMutexForceUnlockCallTimeout);
    let (t, o) = (Timeouts::default(), Options::default());
    assert_eq!((t.Acquire, t.UnlockCall, o.Timeout, o.RetryInterval), (Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO));
}

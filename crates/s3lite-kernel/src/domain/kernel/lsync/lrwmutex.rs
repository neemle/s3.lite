//! PORT OF go-src/internal/lsync/lrwmutex.go (192 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use rand::RngExt;
use tokio_util::sync::CancellationToken;

// State guarded by LRWMutex.mu (Go keeps these as plain fields next to mu).
#[derive(Default)]
pub(crate) struct LrwState {
    id: String,
    source: String,
    is_write_lock: bool,
    r#ref: i32,
}

// LockAttempt - who asks for the lock (id / source, recorded in the state) and in which mode.
#[derive(Clone, Copy)]
struct LockAttempt<'a> {
    id: &'a str,
    source: &'a str,
    is_write_lock: bool,
}

// A LRWMutex is a mutual exclusion lock with timeouts.
#[derive(Default)]
pub struct LRWMutex {
    st: parking_lot::Mutex<LrwState>, // Mutex to prevent multiple simultaneous locks
}

// NewLRWMutex - initializes a new lsync RW mutex.
pub fn new_lrw_mutex() -> LRWMutex {
    LRWMutex::default()
}

impl LRWMutex {
    // Lock holds a write lock on lm.
    //
    // If the lock is already in use, the calling go routine
    // blocks until the mutex is available.
    pub async fn lock_exclusive(&self) {
        const IS_WRITE_LOCK: bool = true;
        let (id, source) = {
            let guard = self.st.lock();
            (guard.id.clone(), guard.source.clone())
        };
        let attempt = LockAttempt {
            id: &id,
            source: &source,
            is_write_lock: IS_WRITE_LOCK,
        };
        self.lock_loop(CancellationToken::new(), attempt, Duration::from_nanos(i64::MAX as u64))
            .await;
    }

    // GetLock tries to get a write lock on lm before the timeout occurs.
    pub async fn get_lock(&self, ctx: CancellationToken, id: &str, source: &str, timeout: Duration) -> bool {
        const IS_WRITE_LOCK: bool = true;
        self.lock_loop(
            ctx,
            LockAttempt {
                id,
                source,
                is_write_lock: IS_WRITE_LOCK,
            },
            timeout,
        )
        .await
    }

    // RLock holds a read lock on lm.
    //
    // If one or more read lock are already in use, it will grant another lock.
    // Otherwise the calling go routine blocks until the mutex is available.
    pub async fn r_lock(&self) {
        const IS_WRITE_LOCK: bool = false;
        let (id, source) = {
            let guard = self.st.lock();
            (guard.id.clone(), guard.source.clone())
        };
        let attempt = LockAttempt {
            id: &id,
            source: &source,
            is_write_lock: IS_WRITE_LOCK,
        };
        self.lock_loop(CancellationToken::new(), attempt, Duration::from_nanos(i64::MAX as u64))
            .await;
    }

    // GetRLock tries to get a read lock on lm before the timeout occurs.
    pub async fn get_r_lock(&self, ctx: CancellationToken, id: &str, source: &str, timeout: Duration) -> bool {
        const IS_WRITE_LOCK: bool = false;
        self.lock_loop(
            ctx,
            LockAttempt {
                id,
                source,
                is_write_lock: IS_WRITE_LOCK,
            },
            timeout,
        )
        .await
    }

    fn lock(&self, attempt: &LockAttempt) -> bool {
        let mut locked = false;
        let mut lm = self.st.lock();

        lm.id = attempt.id.to_string();
        lm.source = attempt.source.to_string();
        if attempt.is_write_lock {
            if lm.r#ref == 0 && !lm.is_write_lock {
                lm.r#ref = 1;
                lm.is_write_lock = true;
                locked = true;
            }
        } else if !lm.is_write_lock {
            lm.r#ref += 1;
            locked = true;
        }

        locked
    }
}

pub(crate) const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(50);

impl LRWMutex {
    // lockLoop will acquire either a read or a write lock
    //
    // The call will block until the lock is granted using a built-in
    // timing randomized back-off algorithm to try again until successful
    async fn lock_loop(&self, ctx: CancellationToken, attempt: LockAttempt<'_>, timeout: Duration) -> bool {
        let retry_ctx = ctx.child_token();
        let deadline = tokio::time::Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(86400 * 365 * 30));

        loop {
            if retry_ctx.is_cancelled() || tokio::time::Instant::now() >= deadline {
                // Caller context canceled or we timedout,
                // return false anyways for both situations.
                return false;
            }
            if self.lock(&attempt) {
                return true;
            }
            let jitter = Duration::from_secs_f64(rand::rng().random::<f64>() * LOCK_RETRY_INTERVAL.as_secs_f64());
            tokio::select! {
                _ = retry_ctx.cancelled() => {
                    return false;
                }
                _ = tokio::time::sleep_until(deadline) => {
                    return false;
                }
                _ = tokio::time::sleep(jitter) => {}
            }
        }
    }

    // Unlock unlocks the write lock.
    //
    // It is a run-time error if lm is not locked on entry to Unlock.
    pub fn unlock_exclusive(&self) {
        let is_write_lock = true;
        let success = self.unlock(is_write_lock);
        if !success {
            panic!("Trying to Unlock() while no Lock() is active");
        }
    }

    // RUnlock releases a read lock held on lm.
    //
    // It is a run-time error if lm is not locked on entry to RUnlock.
    pub fn r_unlock(&self) {
        let is_write_lock = false;
        let success = self.unlock(is_write_lock);
        if !success {
            panic!("Trying to RUnlock() while no RLock() is active");
        }
    }

    fn unlock(&self, is_write_lock: bool) -> bool {
        let mut unlocked = false;
        let mut lm = self.st.lock();

        // Try to release lock.
        if is_write_lock {
            if lm.is_write_lock && lm.r#ref == 1 {
                lm.r#ref = 0;
                lm.is_write_lock = false;
                unlocked = true;
            }
        } else if !lm.is_write_lock && lm.r#ref > 0 {
            lm.r#ref -= 1;
            unlocked = true;
        }

        unlocked
    }

    // ForceUnlock will forcefully clear a write or read lock.
    pub fn force_unlock(&self) {
        let mut lm = self.st.lock();

        lm.r#ref = 0;
        lm.is_write_lock = false;
    }
}

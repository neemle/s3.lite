//! PORT OF go-src/internal/lsync/lrwmutex.go (192 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use rand::Rng;
use tokio_util::sync::CancellationToken;

use s3lite_gostd::vendor::sync::Locker;

// State guarded by LRWMutex.mu (Go keeps these as plain fields next to mu).
#[derive(Default)]
pub struct lrwState {
    id: String,
    source: String,
    isWriteLock: bool,
    r#ref: i32,
}

// LockAttempt - who asks for the lock (id / source, recorded in the state) and in which mode.
#[derive(Clone, Copy)]
struct LockAttempt<'a> {
    id: &'a str,
    source: &'a str,
    isWriteLock: bool,
}

// A LRWMutex is a mutual exclusion lock with timeouts.
#[derive(Default)]
pub struct LRWMutex {
    st: parking_lot::Mutex<lrwState>, // Mutex to prevent multiple simultaneous locks
}

// NewLRWMutex - initializes a new lsync RW mutex.
pub fn NewLRWMutex() -> LRWMutex {
    LRWMutex::default()
}

impl LRWMutex {
    // Lock holds a write lock on lm.
    //
    // If the lock is already in use, the calling go routine
    // blocks until the mutex is available.
    pub async fn Lock(&self) {
        const isWriteLock: bool = true;
        let (id, source) = {
            let g = self.st.lock();
            (g.id.clone(), g.source.clone())
        };
        let attempt = LockAttempt {
            id: &id,
            source: &source,
            isWriteLock,
        };
        self.lockLoop(CancellationToken::new(), attempt, Duration::from_nanos(i64::MAX as u64))
            .await;
    }

    // GetLock tries to get a write lock on lm before the timeout occurs.
    pub async fn GetLock(&self, ctx: CancellationToken, id: &str, source: &str, timeout: Duration) -> bool {
        const isWriteLock: bool = true;
        self.lockLoop(
            ctx,
            LockAttempt {
                id,
                source,
                isWriteLock,
            },
            timeout,
        )
        .await
    }

    // RLock holds a read lock on lm.
    //
    // If one or more read lock are already in use, it will grant another lock.
    // Otherwise the calling go routine blocks until the mutex is available.
    pub async fn RLock(&self) {
        const isWriteLock: bool = false;
        let (id, source) = {
            let g = self.st.lock();
            (g.id.clone(), g.source.clone())
        };
        let attempt = LockAttempt {
            id: &id,
            source: &source,
            isWriteLock,
        };
        self.lockLoop(CancellationToken::new(), attempt, Duration::from_nanos(i64::MAX as u64))
            .await;
    }

    // GetRLock tries to get a read lock on lm before the timeout occurs.
    pub async fn GetRLock(&self, ctx: CancellationToken, id: &str, source: &str, timeout: Duration) -> bool {
        const isWriteLock: bool = false;
        self.lockLoop(
            ctx,
            LockAttempt {
                id,
                source,
                isWriteLock,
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
        if attempt.isWriteLock {
            if lm.r#ref == 0 && !lm.isWriteLock {
                lm.r#ref = 1;
                lm.isWriteLock = true;
                locked = true;
            }
        } else if !lm.isWriteLock {
            lm.r#ref += 1;
            locked = true;
        }

        locked
    }
}

pub const lockRetryInterval: Duration = Duration::from_millis(50);

impl LRWMutex {
    // lockLoop will acquire either a read or a write lock
    //
    // The call will block until the lock is granted using a built-in
    // timing randomized back-off algorithm to try again until successful
    async fn lockLoop(&self, ctx: CancellationToken, attempt: LockAttempt<'_>, timeout: Duration) -> bool {
        let retryCtx = ctx.child_token();
        let deadline = tokio::time::Instant::now()
            .checked_add(timeout)
            .unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(86400 * 365 * 30));

        loop {
            if retryCtx.is_cancelled() || tokio::time::Instant::now() >= deadline {
                // Caller context canceled or we timedout,
                // return false anyways for both situations.
                return false;
            }
            if self.lock(&attempt) {
                return true;
            }
            let d = Duration::from_secs_f64(rand::thread_rng().gen::<f64>() * lockRetryInterval.as_secs_f64());
            tokio::select! {
                _ = retryCtx.cancelled() => {
                    return false;
                }
                _ = tokio::time::sleep_until(deadline) => {
                    return false;
                }
                _ = tokio::time::sleep(d) => {}
            }
        }
    }

    // Unlock unlocks the write lock.
    //
    // It is a run-time error if lm is not locked on entry to Unlock.
    pub fn Unlock(&self) {
        let isWriteLock = true;
        let success = self.unlock(isWriteLock);
        if !success {
            panic!("Trying to Unlock() while no Lock() is active");
        }
    }

    // RUnlock releases a read lock held on lm.
    //
    // It is a run-time error if lm is not locked on entry to RUnlock.
    pub fn RUnlock(&self) {
        let isWriteLock = false;
        let success = self.unlock(isWriteLock);
        if !success {
            panic!("Trying to RUnlock() while no RLock() is active");
        }
    }

    fn unlock(&self, isWriteLock: bool) -> bool {
        let mut unlocked = false;
        let mut lm = self.st.lock();

        // Try to release lock.
        if isWriteLock {
            if lm.isWriteLock && lm.r#ref == 1 {
                lm.r#ref = 0;
                lm.isWriteLock = false;
                unlocked = true;
            }
        } else if !lm.isWriteLock && lm.r#ref > 0 {
            lm.r#ref -= 1;
            unlocked = true;
        }

        unlocked
    }

    // ForceUnlock will forcefully clear a write or read lock.
    pub fn ForceUnlock(&self) {
        let mut lm = self.st.lock();

        lm.r#ref = 0;
        lm.isWriteLock = false;
    }

    // DRLocker returns a sync.Locker interface that implements
    // the Lock and Unlock methods by calling drw.RLock and drw.RUnlock.
    pub fn DRLocker(self: &Arc<Self>) -> Box<dyn Locker> {
        Box::new(drlocker(self.clone()))
    }
}

// type drlocker LRWMutex
pub struct drlocker(Arc<LRWMutex>);

impl Locker for drlocker {
    fn Lock(&self) {
        // TODO(port): sync bridge over async RLock
        s3lite_gostd::vendor::util::block_on(self.0.RLock())
    }
    fn Unlock(&self) {
        self.0.RUnlock()
    }
}

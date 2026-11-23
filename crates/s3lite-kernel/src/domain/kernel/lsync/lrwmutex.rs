//! PORT OF go-src/internal/lsync/lrwmutex.go (192 lines)
#![warn(unused_must_use)]
use std::time::Duration;
use base64::Engine as _;

use rand::RngExt;
use std::num::NonZeroU32;
use tokio_util::sync::CancellationToken;

/// Who holds the mutex. A writer excludes everybody; readers are counted, and a count of zero is not a state of
/// its own (it is `Nobody`).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Holders {
    #[default]
    Nobody,
    Writer,
    Readers(NonZeroU32),
}

/// The two ways to hold the mutex.
#[derive(Clone, Copy)]
enum Mode {
    Write,
    Read,
}

impl Holders {
    /// Takes the mutex in `mode` when that is possible right now.
    fn acquire(&mut self, mode: Mode) -> bool {
        match (mode, *self) {
            (Mode::Write, Holders::Nobody) => *self = Holders::Writer,
            (Mode::Read, Holders::Nobody) => *self = Holders::Readers(NonZeroU32::MIN),
            (Mode::Read, Holders::Readers(count)) => *self = Holders::Readers(count.saturating_add(1)),
            (Mode::Write, Holders::Writer | Holders::Readers(_)) | (Mode::Read, Holders::Writer) => return false,
        }
        true
    }

    /// Gives back a hold taken in `mode`; false when nobody holds the mutex that way.
    fn release(&mut self, mode: Mode) -> bool {
        match (mode, *self) {
            (Mode::Write, Holders::Writer) => *self = Holders::Nobody,
            (Mode::Read, Holders::Readers(count)) => {
                *self = NonZeroU32::new(count.get() - 1).map_or(Holders::Nobody, Holders::Readers);
            }
            _ => return false,
        }
        true
    }
}

// A LRWMutex is a mutual exclusion lock with timeouts.
#[derive(Default)]
pub struct LRWMutex {
    holders: parking_lot::Mutex<Holders>, // Mutex to prevent multiple simultaneous locks
}

// NewLRWMutex - initializes a new lsync RW mutex.
pub fn new_lrw_mutex() -> LRWMutex {
    LRWMutex::default()
}

pub(crate) const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(50);

impl LRWMutex {
    // GetLock tries to get a write lock on lm before the timeout occurs.
    pub async fn get_lock(&self, ctx: CancellationToken, timeout: Duration) -> bool {
        self.lock_loop(ctx, Mode::Write, timeout).await
    }

    // GetRLock tries to get a read lock on lm before the timeout occurs.
    pub async fn get_r_lock(&self, ctx: CancellationToken, timeout: Duration) -> bool {
        self.lock_loop(ctx, Mode::Read, timeout).await
    }

    // lockLoop will acquire either a read or a write lock
    //
    // The call will block until the lock is granted using a built-in
    // timing randomized back-off algorithm to try again until successful
    async fn lock_loop(&self, ctx: CancellationToken, mode: Mode, timeout: Duration) -> bool {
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
            if self.holders.lock().acquire(mode) {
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
        let released = self.holders.lock().release(Mode::Write);
        assert!(released, "Trying to Unlock() while no Lock() is active");
    }

    // RUnlock releases a read lock held on lm.
    //
    // It is a run-time error if lm is not locked on entry to RUnlock.
    pub fn r_unlock(&self) {
        let released = self.holders.lock().release(Mode::Read);
        assert!(released, "Trying to RUnlock() while no RLock() is active");
    }
}

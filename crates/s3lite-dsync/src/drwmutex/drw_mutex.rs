use parking_lot::Mutex as PMutex;
use crate::dsync::Dsync;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::drwmutex::log_lock::{lock_quorum, log, with_timeout};
use crate::drwmutex::drw_mutex_state::{HeldLock, LockerSnapshot};
use crate::drwmutex::release_lock::lock_on_snapshot;
use crate::drwmutex::constants::{DRW_MUTEX_INFINITE, DRW_MUTEX_UNLOCK_CALL_TIMEOUT, LOCK_RETRY_BACK_OFF};
use crate::drwmutex::DRWMutexState;
use crate::drwmutex::Options;
use crate::drwmutex::LockAttempt;
use crate::drwmutex::background_release::BackgroundRelease;
use crate::drwmutex::lock_refresher::LockRefresher;
use crate::drwmutex::LockOwner;
use crate::drwmutex::LockRequest;
use crate::drwmutex::ReleaseTarget;

// A DRWMutex is a distributed mutual exclusion lock.
pub struct DRWMutex {
    pub names: Vec<String>,
    pub(super) state: PMutex<DRWMutexState>,
    pub(super) clnt: Arc<Dsync>,
    pub(super) refresh_interval: Duration,
    pub(super) lock_retry_min_interval: Duration,
}

impl DRWMutex {
// Lock holds a write lock on dm.
    //
    // If the lock is already in use, the calling go routine
    // blocks until the mutex is available.
    pub async fn lock_exclusive(&self, id: &str, source: &str) {
        let request = LockRequest { id, source, is_read_lock: false };
        self.lock_blocking(CancellationToken::new(), None, request, Options { timeout: DRW_MUTEX_INFINITE, ..Default::default() })
            .await;
    }

// GetLock tries to get a write lock on dm before the timeout elapses.
    //
    // If the lock is already in use, the calling go routine
    // blocks until either the mutex becomes available and return success or
    // more time has passed than the timeout value and return false.
    pub async fn get_lock(&self, ctx: CancellationToken, cancel: Option<Arc<dyn Fn() + Send + Sync>>, owner: LockOwner<'_>, opts: Options) -> bool {
        self.lock_blocking(ctx, cancel, owner.request(false), opts).await
    }

// RLock holds a read lock on dm.
    //
    // If one or more read locks are already in use, it will grant another lock.
    // Otherwise the calling go routine blocks until the mutex is available.
    pub async fn r_lock(&self, id: &str, source: &str) {
        let request = LockRequest { id, source, is_read_lock: true };
        self.lock_blocking(CancellationToken::new(), None, request, Options { timeout: DRW_MUTEX_INFINITE, ..Default::default() })
            .await;
    }

// GetRLock tries to get a read lock on dm before the timeout elapses.
    //
    // If one or more read locks are already in use, it will grant another lock.
    // Otherwise the calling go routine blocks until either the mutex becomes
    // available and return success or more time has passed than the timeout
    // value and return false.
    pub async fn get_r_lock(&self, ctx: CancellationToken, cancel: Option<Arc<dyn Fn() + Send + Sync>>, owner: LockOwner<'_>, opts: Options) -> bool {
        self.lock_blocking(ctx, cancel, owner.request(true), opts).await
    }

// The wait before the next attempt: the configured retry interval, else the randomized back-off.
    fn retry_interval(&self, opts: &Options, attempt: &mut u32) -> Duration {
        // TODO(port): `case opts.RetryInterval < 0: return false` (Duration is unsigned here)
        if opts.retry_interval > Duration::ZERO {
            return opts.retry_interval;
        }
        *attempt += 1;
        let back_off = &*LOCK_RETRY_BACK_OFF;
        back_off(&mut rand::rng(), *attempt)
    }

// The lockers that granted the lock are recorded, and the lock is refreshed continuously from now on.
    fn lock_granted(
        &self,
        attempt: &LockAttempt<'_>,
        slots: Vec<String>,
        snapshot: LockerSnapshot,
        lock_loss_callback: Option<Arc<dyn Fn() + Send + Sync>>,
    ) {
        let refresh = CancellationToken::new();
        {
            let mut guard = self.state.lock();
            let held = if attempt.req.is_read_lock { &mut guard.read_lock } else { &mut guard.write_lock };
            *held = Some(HeldLock { snapshot, slots, cancel_refresh: refresh.clone() });
        }
        log(format!("lockBlocking {}/{} for {:?}: granted\n", attempt.req.id, attempt.req.source, attempt.names));

        // Refresh lock continuously and cancel if there is no quorum in the lock anymore
        self.start_continuous_lock_refresh(refresh, lock_loss_callback, attempt);
    }

// lockBlocking will try to acquire either a read or a write lock
    //
    // The function will loop using a built-in timing randomized back-off
    // algorithm until either the lock is acquired successfully or more
    // time has elapsed than the timeout value.
    pub(crate) async fn lock_blocking(
        &self,
        ctx: CancellationToken,
        lock_loss_callback: Option<Arc<dyn Fn() + Send + Sync>>,
        request: LockRequest<'_>,
        opts: Options,
    ) -> bool {
        // Add total timeout
        let (ctx, _cancel) = with_timeout(&ctx, opts.timeout);
        let mut locks = Vec::new();
        let mut retries: u32 = 0;

        loop {
            if ctx.is_cancelled() {
                return false;
            }
            let snapshot = (self.clnt.get_lockers)();
            let peers = snapshot.0.len();
            let quorum = lock_quorum(peers, request.is_read_lock);
            let attempt = LockAttempt { req: request, tolerance: peers as isize - quorum, quorum, names: &self.names };
            log(attempt.describe(&opts, peers));
            if lock_on_snapshot(&ctx, &self.clnt, &mut locks, &attempt, &snapshot).await {
                self.lock_granted(&attempt, locks, snapshot, lock_loss_callback);
                return true;
            }

            let retry_interval = self.retry_interval(&opts, &mut retries);
            tokio::select! {
                _ = ctx.cancelled() => {
                    return false;
                }
                _ = tokio::time::sleep(retry_interval) => {}
            }
        }
    }

    fn start_continuous_lock_refresh(
        &self,
        ctx: CancellationToken,
        lock_loss_callback: Option<Arc<dyn Fn() + Send + Sync>>,
        attempt: &LockAttempt<'_>,
    ) {
        let refresher = LockRefresher {
            clnt: self.clnt.clone(),
            interval: self.refresh_interval,
            id: attempt.req.id.to_string(),
            source: attempt.req.source.to_string(),
            quorum: attempt.quorum,
            lock_loss_callback,
        };
        tokio::spawn(refresher.run(ctx));
    }

// Transfers the held locks to the release task; it is a run-time error to hold none.
    fn take_held_lock(&self, is_read_lock: bool) -> HeldLock {
        let mut guard = self.state.lock();
        let held = if is_read_lock { &mut guard.read_lock } else { &mut guard.write_lock };
        held.take().unwrap_or_else(|| {
            let (unlock, lock) = if is_read_lock { ("RUnlock()", "RLock()") } else { ("Unlock()", "Lock()") };
            panic!("Trying to {unlock} while no {lock} is active");
        })
    }

// The unlocking that no longer blocks on the network or on missing quorum: the held locks are released in a task.
    fn release_in_background(&self, is_read_lock: bool, ctx: CancellationToken, bound_by_unlock_timeout: bool) {
        let HeldLock { snapshot: (rest_clnts, owner), slots: locks, cancel_refresh } =
            self.take_held_lock(is_read_lock);
        cancel_refresh.cancel();

        // Tolerance is not set, defaults to half of the locker clients.
        let tolerance: isize = (rest_clnts.len() / 2) as isize;
        let release = BackgroundRelease {
            clnt: self.clnt.clone(),
            rel: ReleaseTarget { owner, is_read_lock, names: self.names.clone(), tolerance },
            rest_clnts,
            retry_min: self.lock_retry_min_interval,
            started: tokio::time::Instant::now(), // tokio clock: follows a paused test clock
        };
        // Do async unlocking.
        // This means unlock will no longer block on the network or missing quorum.
        tokio::spawn(async move {
            if !bound_by_unlock_timeout {
                return release.run(&ctx, locks).await;
            }
            let (ctx, _done) = with_timeout(&ctx, DRW_MUTEX_UNLOCK_CALL_TIMEOUT);
            release.run(&ctx, locks).await;
        });
    }

// Unlock unlocks the write lock.
    //
    // It is a run-time error if dm is not locked on entry to Unlock.
    pub fn unlock_exclusive(&self, ctx: CancellationToken) {
        self.release_in_background(false, ctx, true);
    }

// RUnlock releases a read lock held on dm.
    //
    // It is a run-time error if dm is not locked on entry to RUnlock.
    pub fn r_unlock(&self, ctx: CancellationToken) {
        self.release_in_background(true, ctx, false);
    }
}

#[cfg(test)]
mod membership_tests;

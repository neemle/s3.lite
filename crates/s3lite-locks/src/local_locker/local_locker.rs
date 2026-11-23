use s3lite_dsync as dsync;
use parking_lot::Mutex as PLMutex;
use s3lite_dsync;
use s3lite_host_ports::HostPorts;
use std::time::Duration;
use anyhow::{Error, Result, anyhow};
use s3lite_types::reloc::misc::MAX_DELETE_LIST;
use s3lite_time::Timestamp;
use std::sync::atomic::{AtomicI32, Ordering};
use parking_lot::MutexGuard;
use tokio_util::sync::CancellationToken;
use crate::local_locker::constants::LISTING_LOCK_WAIT;
use crate::local_locker::local_locker_state::LocalLockerState;
use crate::local_locker::lock_attempt::LockAttempt;
use crate::local_locker::lock_kind::LockKind;
use crate::local_locker::removal::Removal;
use crate::local_locker::wait_queue::WaitQueue;
use crate::local_locker::lock_stats::LockStats;
use crate::local_locker::local_lock_map::LocalLockMap;

// localLocker implements Dsync.NetLocker
//
//msgp:ignore localLocker
pub struct LocalLocker {
    pub mutex: PLMutex<LocalLockerState>, // guards lockMap, lockUID and listingWaiters
    pub wait_queue: WaitQueue,

    // the following are updated on every cleanup defined in lockValidityDuration
    pub readers: AtomicI32,
    pub writers: AtomicI32,
    pub last_cleanup: PLMutex<Option<Timestamp>>, // atomic.Pointer[time.Time]
    /// The name of this node as the locker reports it (`String()` is the local endpoint host); the composition code reads it from
    /// the process state.
    pub name: Box<dyn Fn() -> String + Send + Sync>,
    pub host: HostPorts<'static>,
}

impl LocalLocker {
pub fn new(host: HostPorts<'static>, name: Box<dyn Fn() -> String + Send + Sync>) -> Self {
        Self {
            host,
            mutex: PLMutex::new(LocalLockerState::with_capacity(1000)),
            wait_queue: WaitQueue::default(),
            readers: AtomicI32::new(0),
            writers: AtomicI32::new(0),
            last_cleanup: PLMutex::new(None),
            name,
        }
    }

/// The requests waiting for the lock table (the number `stats` reports as the lock queue).
    pub fn wait_queue(&self) -> &WaitQueue {
        &self.wait_queue
    }

// getMutex will lock the mutex.
    // Drop the returned guard to unlock.
    pub fn get_mutex(&self) -> MutexGuard<'_, LocalLockerState> {
        let _ticket = self.wait_queue.enter();
        self.mutex.lock()
    }

pub fn string(&self) -> String {
        (self.name)()
    }

// Waits the bounded listing recovery interval (or a cancel), then takes the mutex again and gives back this
    // waiter's slot. Readers or another writer may have entered while the mutex was released.
    pub async fn rejoin_after_listing_wait(&self, ctx: &CancellationToken) -> Result<MutexGuard<'_, LocalLockerState>> {
        tokio::select! {
            _ = ctx.cancelled() => {}
            _ = tokio::time::sleep(LISTING_LOCK_WAIT) => {}
        }
        let mut state = self.get_mutex();
        state.listing_waiters -= 1;
        if ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }
        Ok(state)
    }
}

impl LocalLocker {
pub async fn lock_exclusive(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        if args.resources.len() as i64 > MAX_DELETE_LIST {
            return Err(anyhow!("internal error: localLocker.Lock called with more than {MAX_DELETE_LIST} resources"));
        }

        // If we have too many waiting, reject this at once.
        if self.wait_queue.is_overloaded() {
            return Ok(false);
        }
        // Wait for mutex
        // (the guard is scoped so it is never held across the await below)
        {
            let mut state = self.get_mutex();
            if ctx.is_cancelled() {
                return Err(anyhow!("context canceled"));
            }
            if let LockAttempt::Settled(granted) = state.attempt_write_lock(&args) {
                return Ok(granted);
            }
        } // l.mutex.Unlock()
        // Restore the mutex before returning to the existing deferred unlock.
        let mut state = self.rejoin_after_listing_wait(&ctx).await?;
        if self.wait_queue.is_overloaded() || !state.can_take_lock(&args.resources) {
            return Ok(false);
        }
        state.grant_write_lock(&args);
        Ok(true)
    }
}

impl LocalLocker {
pub async fn unlock_exclusive(&self, _: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        if args.resources.len() as i64 > MAX_DELETE_LIST {
            return Err(anyhow!("internal error: localLocker.Unlock called with more than {MAX_DELETE_LIST} resources"));
        }

        let mut state = self.get_mutex();

        let mut reply = false;
        let mut err: Option<Error> = None;
        for resource in &args.resources {
            match state.remove_entry(resource, &args, LockKind::Write) {
                Removal::Removed => reply = true,
                // Unless it is a write lock reject it.
                Removal::OtherKind => err = Some(anyhow!("unlock attempted on a read locked entity: {resource}")),
                Removal::NotHeld | Removal::NoMatch => {}
            }
        }
        err.map_or(Ok(reply), Err)
    }

pub async fn r_lock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        if args.resources.len() != 1 {
            return Err(anyhow!("internal error: localLocker.RLock called with more than one resource"));
        }
        // If we have too many waiting, reject this at once.
        if self.wait_queue.is_overloaded() {
            return Ok(false);
        }

        // Wait for mutex
        // (the guard is scoped so it is never held across the await below)
        let resource = args.resources[0].clone();
        {
            let mut state = self.get_mutex();
            if ctx.is_cancelled() {
                return Err(anyhow!("context canceled"));
            }
            if let LockAttempt::Settled(granted) = state.attempt_read_lock(&resource, &args) {
                return Ok(granted);
            }
        } // l.mutex.Unlock()
        // Restore the mutex before the existing deferred unlock, then use
        // the current holders in the normal read-lock grant path below.
        let mut state = self.rejoin_after_listing_wait(&ctx).await?;
        if self.wait_queue.is_overloaded() {
            return Ok(false);
        }
        Ok(state.grant_read_lock(&resource, &args))
    }

pub async fn r_unlock(&self, _: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        if args.resources.len() != 1 {
            return Err(anyhow!("internal error: localLocker.RUnlock called with {} resources, want one", args.resources.len()));
        }

        let resource = &args.resources[0];
        match self.get_mutex().remove_entry(resource, &args, LockKind::Read) {
            // A write-lock is held, cannot release a read lock
            Removal::OtherKind => Err(anyhow!("RUnlock attempted on a write locked entity: {resource}")),
            // No lock is held on the given name, or the entry is gone already.
            Removal::NotHeld | Removal::NoMatch | Removal::Removed => Ok(true),
        }
    }
}

impl LocalLocker {
pub fn dup_lock_map(&self) -> LocalLockMap {
        self.get_mutex().lock_map.clone()
    }

pub fn close(&self) -> Result<()> {
        Ok(())
    }

// IsOnline - local locker is always online.
    pub fn is_online(&self) -> bool {
        true
    }

// IsLocal - local locker returns true.
    pub fn is_local(&self) -> bool {
        true
    }

pub async fn force_unlock(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        if ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }

        let mut state = self.get_mutex();
        if args.uid.is_empty() {
            state.force_unlock_resources(&args.resources);
            return Ok(true);
        }
        Ok(state.force_unlock_uid(&args.uid))
    }

pub async fn refresh(&self, ctx: CancellationToken, args: dsync::LockArgs) -> Result<bool> {
        if ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }

        let mut state = self.get_mutex();
        Ok(state.refresh(&args.uid))
    }

// Similar to removeEntry but only removes an entry only if the lock entry exists in map.
    pub fn expire_old_locks(&self, interval: Duration) {
        let tally = self.get_mutex().expire_older_than(interval);
        *self.last_cleanup.lock() = Some(Timestamp::now());
        self.readers.store(tally.readers, Ordering::SeqCst);
        self.writers.store(tally.writers, Ordering::SeqCst);
    }

pub fn stats(&self) -> LockStats {
        LockStats {
            total: self.mutex.lock().lock_map.len() as i64,
            reads: self.readers.load(Ordering::SeqCst) as i64,
            writes: self.writers.load(Ordering::SeqCst) as i64,
            lock_queue: self.wait_queue.queued() as i64,
            last_cleanup: *self.last_cleanup.lock(),
            ..Default::default()
        }
    }
}

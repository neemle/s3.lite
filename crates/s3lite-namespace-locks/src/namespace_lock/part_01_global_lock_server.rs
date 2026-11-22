use std::sync::Arc;
use std::time::Duration;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use std::collections::HashMap;
use anyhow::Result;
use s3lite_service_core::cmd::get_source;
use crate::lock_failure;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_object_support::paths_join_prefix;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_dsync;
use s3lite_kernel::domain::kernel::lsync;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use parking_lot::Mutex as PLMutex;
use std::sync::atomic::{AtomicI32, Ordering};
use tokio_util::sync::CancellationToken;


pub use s3lite_ports::ports::locking::RWLocker;

pub use s3lite_types::reloc::locking::{LockContext, NsObjects};

/// newNSLock - return a new name space lock map.
pub fn new_ns_lock(is_dist_erasure: bool) -> Arc<NsLockMap> {
    let ns_mutex = NsLockMap {
        is_dist_erasure,
        lock_map: PLMutex::new(HashMap::new()),
    };
    // (Go leaves lockMap nil for isDistErasure; an empty map is equivalent as it is never used)
    Arc::new(ns_mutex)
}

/// nsLock - provides primitives for locking critical namespace regions.
pub struct NsLock {
    pub r#ref: AtomicI32,
    // embedded *lsync.LRWMutex
    pub lrw_mutex: lsync::LRWMutex,
}

/// nsLockMap - namespace lock map, provides primitives to Lock,
/// Unlock, RLock and RUnlock.
pub struct NsLockMap {
    /// Indicates if namespace is part of a distributed setup.
    pub is_dist_erasure: bool,
    // lockMap guarded by lockMapMutex (Go keeps them as two fields; merged here)
    pub lock_map: PLMutex<HashMap<String, Arc<NsLock>>>,
}


/// One request for a namespace lock: the resource, the kind of lock and for how long.
pub struct LockRequest<'a> {
    pub volume: &'a str,
    pub path: &'a str,
    pub read_lock: bool,
    pub timeout: Duration,
}

impl NsLockMap {
    /// Takes a reference to the entry of the resource, creating it when it is not there.
    fn acquire_entry(&self, resource: &str) -> Arc<NsLock> {
        let mut lock_map = self.lock_map.lock();
        // Add a count to indicate that a parallel unlock doesn't clear this entry.
        let ns_lock = lock_map
            .get(resource)
            .cloned()
            .unwrap_or_else(|| Arc::new(NsLock { r#ref: AtomicI32::new(0), lrw_mutex: lsync::new_lrw_mutex() }));
        ns_lock.r#ref.fetch_add(1, Ordering::SeqCst);
        lock_map.insert(resource.to_string(), ns_lock.clone());
        ns_lock
    }

    /// Drops one reference to the entry of the resource; the last one removes it from the map.
    fn release_entry(&self, resource: &str, ns_lock: &NsLock) {
        let mut lock_map = self.lock_map.lock();
        let remaining = ns_lock.r#ref.fetch_sub(1, Ordering::SeqCst) - 1;
        if remaining == 0 {
            // Remove from the map if there are no more references.
            lock_map.remove(resource);
        }
    }

    /// Lock the namespace resource.
    pub async fn lock(&self, ctx: &Ctx, request: &LockRequest<'_>) -> bool {
        let resource = path_join(&[request.volume, request.path]);
        let ns_lock = self.acquire_entry(&resource);

        // Locking here will block (until timeout).
        let locked: bool = if request.read_lock {
            ns_lock.lrw_mutex.get_r_lock(ctx.clone().into(), request.timeout).await
        } else {
            ns_lock.lrw_mutex.get_lock(ctx.clone().into(), request.timeout).await
        };

        if !locked {
            // We failed to get the lock: decrement ref count.
            self.release_entry(&resource, &ns_lock);
        }

        locked
    }

    /// Unlock the namespace resource.
    pub fn unlock(&self, volume: &str, path: &str, read_lock: bool) {
        let resource = path_join(&[volume, path]);
        let Some(ns_lock) = self.lock_map.lock().get(&resource).cloned() else {
            return;
        };
        if read_lock {
            ns_lock.lrw_mutex.r_unlock();
        } else {
            ns_lock.lrw_mutex.unlock_exclusive();
        }
        self.release_entry(&resource, &ns_lock);
    }
}

/// dsync's distributed lock instance.
pub struct DistLockInstance {
    pub rw_mutex: dsync::DRWMutex,
    pub ops_id: String,
}

impl DistLockInstance {
    /// Takes the lock on a child context of `ctx`, which is canceled when the lock is lost or released; the context is
    /// canceled at once when the lock cannot be taken.
    async fn acquire(&self, ctx: &Ctx, timeout: &DynamicTimeout, lock_source: &str, read_lock: bool) -> Result<LockContext> {
        let start = utc_now();
        let new_ctx = ctx.child();
        let cancel = new_ctx.clone();
        let on_lost = {
            let cancel = cancel.clone();
            Arc::new(move || cancel.cancel())
        };
        let owner = dsync::LockOwner { id: &self.ops_id, source: lock_source };
        let options = dsync::Options { timeout: timeout.timeout(), retry_interval: timeout.retry_interval() };
        let locked = if read_lock {
            self.rw_mutex.get_r_lock(new_ctx.clone().into(), Some(on_lost), owner, options).await
        } else {
            self.rw_mutex.get_lock(new_ctx.clone().into(), Some(on_lost), owner, options).await
        };
        if !locked {
            timeout.log_failure();
            let failure = lock_failure(&new_ctx);
            cancel.cancel();
            return Err(failure);
        }
        timeout.log_success((utc_now() - start).to_std().unwrap_or_default());
        Ok(LockContext { ctx: new_ctx, cancel: Some(Arc::new(move || cancel.cancel())) })
    }
}

#[async_trait]
impl RWLocker for DistLockInstance {
    /// Lock - block until write lock is taken or timeout has occurred.
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.acquire(ctx, timeout, &get_source(2), false).await
    }

    /// Unlock - block until write lock is released.
    fn unlock_exclusive(&self, lock_context: LockContext) {
        if let Some(cancel) = &lock_context.cancel {
            cancel();
        }
        self.rw_mutex.unlock_exclusive(CancellationToken::new());
    }

    /// RLock - block until read lock is taken or timeout has occurred.
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.acquire(ctx, timeout, &get_source(2), true).await
    }

    /// RUnlock - block until read lock is released.
    fn r_unlock(&self, lock_context: LockContext) {
        if let Some(cancel) = &lock_context.cancel {
            cancel();
        }
        self.rw_mutex.r_unlock(lock_context.ctx.into());
    }
}

/// localLockInstance - frontend/top-level interface for namespace locks.
pub struct LocalLockInstance {
    pub ns: Arc<NsLockMap>,
    pub volume: String,
    pub paths: Vec<String>,
}

impl NsLockMap {
    /// NewNSLock - returns a lock instance for a given volume and
    /// path. The returned lockInstance object encapsulates the nsLockMap,
    /// volume, path and operation ID.
    pub fn new_ns_lock(
        self: &Arc<Self>,
        lockers: Arc<dyn Fn() -> (Vec<Option<Arc<dyn dsync::NetLocker>>>, String) + Send + Sync>,
        volume: &str,
        paths: impl NsObjects,
    ) -> Arc<dyn RWLocker> {
        let mut paths: Vec<String> = paths.ns_objects();
        paths.sort();
        if self.is_dist_erasure {
            let path_refs: Vec<&str> = paths.iter().map(std::string::String::as_str).collect();
            let drwmutex = dsync::new_drw_mutex(
                Arc::new(dsync::Dsync {
                    get_lockers: lockers,
                    timeouts: dsync::DEFAULT_TIMEOUTS,
                }),
                paths_join_prefix(volume, &path_refs),
            );
            return Arc::new(DistLockInstance { rw_mutex: drwmutex, ops_id: must_get_uuid() });
        }
        Arc::new(LocalLockInstance { ns: self.clone(), volume: volume.to_string(), paths })
    }
}

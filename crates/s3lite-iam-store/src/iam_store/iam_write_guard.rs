use s3lite_ports::cmd::iam_cache::IamCache;
use crate::iam_store::iam_format_policy_cache::write_cache;

/// Write access to the IAM cache, Go's `store.lock()` / `defer store.unlock()` pair as an RAII guard: `writeMu` is
/// taken first, then the cache write lock, and both are released on drop (cache first, then `writeMu`), exactly
/// the order of Go's `lock()`/`unlock()`. `unlockCache`/`relockCache` are Go's temporary `IAMStorageAPI.unlock()` /
/// `IAMStorageAPI.lock()` around a storage read that keeps `writeMu` (writers stay serialized, readers proceed).
pub struct IamWriteGuard<'a> {
    pub(super) cache: Option<parking_lot::RwLockWriteGuard<'a, IamCache>>,
    pub(super) lock: &'a parking_lot::RwLock<IamCache>,
    pub(super) _write_mu: tokio::sync::MutexGuard<'a, ()>,
}

impl IamWriteGuard<'_> {
    /// Releases the cache lock only; `writeMu` stays held. The cache is unreachable until `relockCache`.
    pub fn unlock_cache(&mut self) {
        self.cache = None;
    }

    /// Takes the cache write lock back after `unlockCache`.
    pub fn relock_cache(&mut self) {
        if self.cache.is_none() {
            self.cache = Some(write_cache(self.lock));
        }
    }
}

impl std::ops::Deref for IamWriteGuard<'_> {
    type Target = IamCache;
    fn deref(&self) -> &IamCache {
        self.cache.as_deref().expect("IAM cache lock released: relockCache before touching the cache")
    }
}

impl std::ops::DerefMut for IamWriteGuard<'_> {
    fn deref_mut(&mut self) -> &mut IamCache {
        self.cache.as_deref_mut().expect("IAM cache lock released: relockCache before touching the cache")
    }
}

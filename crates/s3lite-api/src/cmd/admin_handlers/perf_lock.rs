use crate::cmd::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

/// The namespace lock of a speed test: released when dropped.
pub(crate) struct PerfLock {
    pub(super) lock: Arc<dyn RWLocker>,
    pub(super) held: LockContext,
}

impl PerfLock {
/// The context of the lock: it ends when the lock is lost.
    pub fn ctx(&self) -> Ctx {
        self.held.context()
    }
}

impl Drop for PerfLock {
    fn drop(&mut self) {
        self.lock.unlock_exclusive(self.held.clone());
    }
}

use anyhow::anyhow;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use crate::cmd::LocalLockInstance;
use s3lite_types::reloc::locking::LockContext;
use anyhow::Result;
use s3lite_ctx::Ctx;
use async_trait::async_trait;



#[async_trait]
impl RWLocker for LocalLockInstance {
    /// Lock - block until write lock is taken or timeout has occurred.
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.lock_all(ctx, timeout, false).await
    }

    /// Unlock - block until write lock is released.
    fn unlock_exclusive(&self, lock_context: LockContext) {
        self.unlock_all(lock_context, false);
    }

    /// RLock - block until read lock is taken or timeout has occurred.
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        self.lock_all(ctx, timeout, true).await
    }

    /// RUnlock - block until read lock is released.
    fn r_unlock(&self, lock_context: LockContext) {
        self.unlock_all(lock_context, true);
    }
}


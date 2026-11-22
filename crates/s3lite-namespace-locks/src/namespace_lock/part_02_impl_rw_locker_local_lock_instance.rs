use std::sync::Arc;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use anyhow::Error;
use crate::LocalLockInstance;
use s3lite_types::reloc::locking::LockContext;
use crate::LockRequest;
use s3lite_types::cmd::OperationTimedOut;
use anyhow::Result;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ctx::Ctx;
use async_trait::async_trait;

/// Why a lock could not be taken: the context was canceled, or the wait timed out.
pub fn lock_failure(ctx: &Ctx) -> Error {
    match ctx.err() {
        Some(error) if error == s3lite_ctx::CtxError::Canceled => error.into(),
        _ => OperationTimedOut {}.into(),
    }
}

impl LocalLockInstance {
    /// Takes the lock of every path in order; when one cannot be had, the ones taken so far are released again.
    async fn lock_all(&self, ctx: &Ctx, timeout: &DynamicTimeout, read_lock: bool) -> Result<LockContext> {
        let start = utc_now();
        for (taken, path) in self.paths.iter().enumerate() {
            let request = LockRequest { volume: &self.volume, path, read_lock, timeout: timeout.timeout() };
            if !self.ns.lock(ctx, &request).await {
                timeout.log_failure();
                self.unlock_first(taken, read_lock);
                return Err(lock_failure(ctx));
            }
        }
        timeout.log_success((utc_now() - start).to_std().unwrap_or_default());
        Ok(LockContext { ctx: ctx.clone(), cancel: Some(Arc::new(|| {})) })
    }

    /// Releases the locks of the first `count` paths.
    fn unlock_first(&self, count: usize, read_lock: bool) {
        for path in &self.paths[..count] {
            self.ns.unlock(&self.volume, path, read_lock);
        }
    }

    fn unlock_all(&self, lock_context: LockContext, read_lock: bool) {
        if let Some(cancel) = &lock_context.cancel {
            cancel();
        }
        self.unlock_first(self.paths.len(), read_lock);
    }
}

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


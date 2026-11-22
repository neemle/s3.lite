use super::super::*;
use crate::prelude::*;
use super::*;
use crate::cmd::DistLockInstance;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use anyhow::Result;
use crate::cmd::get_source;
use s3lite_dsync;
use s3lite_kernel::domain::kernel::lsync;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use parking_lot::Mutex as PLMutex;
use std::sync::atomic::{AtomicI32, Ordering};
use tokio_util::sync::CancellationToken;


pub use s3lite_ports::ports::locking::RWLocker;

pub use s3lite_types::reloc::locking::{LockContext, NsObjects};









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



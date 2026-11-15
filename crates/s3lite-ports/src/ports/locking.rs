//! Locking ports. Replace Go `dsync.NetLocker` (internal/dsync/rpc-client-interface.go) and `RWLocker`
//! (cmd/namespace-lock.go).
pub use s3lite_types::reloc::locking::NsObjects;
use s3lite_kernel::domain::kernel::dynamic_timeouts::dynamicTimeout;
use s3lite_types::reloc::locking::LockContext;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

// NetLocker is defined next to DRWMutex in the dsync crate (it is the contract of the quorum mutex).
pub use s3lite_dsync::NetLocker;

/// RWLocker - locker interface to introduce GetRLock, RUnlock.
#[async_trait]
pub trait RWLocker: Send + Sync {
    async fn GetLock(&self, ctx: &Ctx, timeout: &dynamicTimeout) -> Result<LockContext>;
    fn Unlock(&self, lkCtx: LockContext);
    async fn GetRLock(&self, ctx: &Ctx, timeout: &dynamicTimeout) -> Result<LockContext>;
    fn RUnlock(&self, lkCtx: LockContext);
}

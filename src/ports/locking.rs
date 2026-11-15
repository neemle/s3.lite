//! Locking ports. Replace Go `dsync.NetLocker` (internal/dsync/rpc-client-interface.go) and `RWLocker`
//! (cmd/namespace-lock.go).
pub use crate::cmd::NsObjects;
use crate::cmd::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

// NetLocker is defined next to DRWMutex in the dsync crate (it is the contract of the quorum mutex).
pub use crate::internal::dsync::NetLocker;

/// RWLocker - locker interface to introduce GetRLock, RUnlock.
#[async_trait]
pub trait RWLocker: Send + Sync {
    async fn GetLock(&self, ctx: &Ctx, timeout: &dynamicTimeout) -> Result<LockContext>;
    fn Unlock(&self, lkCtx: LockContext);
    async fn GetRLock(&self, ctx: &Ctx, timeout: &dynamicTimeout) -> Result<LockContext>;
    fn RUnlock(&self, lkCtx: LockContext);
}

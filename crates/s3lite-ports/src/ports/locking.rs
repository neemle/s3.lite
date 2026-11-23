//! Locking ports. Replace Go `dsync.NetLocker` (internal/dsync/rpc-client-interface.go) and `RWLocker`
//! (cmd/namespace-lock.go).
pub use s3lite_types::reloc::locking::NsObjects;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_types::reloc::locking::LockContext;
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;
use async_trait::async_trait;

// NetLocker is defined next to DRWMutex in the dsync crate (it is the contract of the quorum mutex).
pub use s3lite_dsync::NetLocker;

/// RWLocker - locker interface to introduce GetRLock, RUnlock.
#[async_trait]
pub trait RWLocker: Send + Sync {
    async fn get_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext>;
    fn unlock_exclusive(&self, lk_ctx: LockContext);
    async fn get_r_lock(&self, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext>;
    fn r_unlock(&self, lk_ctx: LockContext);
}

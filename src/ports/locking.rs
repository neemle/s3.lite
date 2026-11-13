//! Locking ports. Replace Go `dsync.NetLocker` (internal/dsync/rpc-client-interface.go) and `RWLocker`
//! (cmd/namespace-lock.go).
pub use crate::cmd::NsObjects;
use crate::cmd::*;
use crate::internal::dsync::*;
use crate::prelude::*;
use crate::vendor::context::Context;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

// NetLocker is dsync compatible locker interface.
// (context.Context -> CancellationToken)
#[async_trait]
pub trait NetLocker: Send + Sync {
    // Do read lock for given LockArgs.  It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of lock request operation.
    async fn RLock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Do write lock for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of lock request operation.
    async fn Lock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Do read unlock for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of unlock request operation.
    // Canceling the context will abort the remote call.
    // In that case, the resource may or may not be unlocked.
    async fn RUnlock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Do write unlock for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of unlock request operation.
    // Canceling the context will abort the remote call.
    // In that case, the resource may or may not be unlocked.
    async fn Unlock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Refresh the given lock to prevent it from becoming stale
    async fn Refresh(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Unlock (read/write) forcefully for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of unlock request operation.
    async fn ForceUnlock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Returns underlying endpoint of this lock client instance.
    fn String(&self) -> String;

    // Close closes any underlying connection to the service endpoint
    fn Close(&self) -> Result<()>;

    // Is the underlying connection online? (is always true for any local lockers)
    fn IsOnline(&self) -> bool;

    // Is the underlying locker local to this server?
    fn IsLocal(&self) -> bool;
}

/// RWLocker - locker interface to introduce GetRLock, RUnlock.
#[async_trait]
pub trait RWLocker: Send + Sync {
    async fn GetLock(&self, ctx: &Context, timeout: &dynamicTimeout) -> Result<LockContext>;
    fn Unlock(&self, lkCtx: LockContext);
    async fn GetRLock(&self, ctx: &Context, timeout: &dynamicTimeout) -> Result<LockContext>;
    fn RUnlock(&self, lkCtx: LockContext);
}

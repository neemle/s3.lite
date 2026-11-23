//! PORT OF go-src/internal/dsync/locker.go (67 lines)
#![warn(unused_must_use)]
use crate::drwmutex::force_unlock;
use crate::lock_args::LockArgs;
use crate::prelude::Result;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

// The trait lives here (rank R2) so that dsync does not depend on the ports crate; `ports::locking` re-exports it.
// NetLocker is dsync compatible locker interface.
// (context.Context -> CancellationToken)
#[async_trait]
pub trait NetLocker: Send + Sync {
    // Do read lock for given LockArgs.  It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of lock request operation.
    async fn r_lock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Do write lock for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of lock request operation.
    async fn lock_exclusive(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Do read unlock for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of unlock request operation.
    // Canceling the context will abort the remote call.
    // In that case, the resource may or may not be unlocked.
    async fn r_unlock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Do write unlock for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of unlock request operation.
    // Canceling the context will abort the remote call.
    // In that case, the resource may or may not be unlocked.
    async fn unlock_exclusive(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Refresh the given lock to prevent it from becoming stale
    async fn refresh(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Unlock (read/write) forcefully for given LockArgs. It should return
    // * a boolean to indicate success/failure of the operation
    // * an error on failure of unlock request operation.
    async fn force_unlock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool>;

    // Returns underlying endpoint of this lock client instance.
    fn string(&self) -> String;

    // Close closes any underlying connection to the service endpoint
    fn close(&self) -> Result<()>;

    // Is the underlying connection online? (is always true for any local lockers)
    fn is_online(&self) -> bool;

    // Is the underlying locker local to this server?
    fn is_local(&self) -> bool;
}

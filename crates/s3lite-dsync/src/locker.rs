//! PORT OF go-src/internal/dsync/locker.go (67 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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

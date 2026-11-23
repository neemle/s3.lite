use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;

// nsLockRequest is one lock of a transactional acquisition.
pub struct NsLockRequest<'a> {
    // newLock returns a new instance of the lock for each attempt. An
    // instance names its holder, and a distributed unlock retries in the
    // background; a later attempt with the same instance could be released
    // by such a retry of the attempt before.
    pub new_lock: Box<dyn Fn() -> Arc<dyn RWLocker> + Send + Sync + 'a>,
    pub write: bool,
    // atomic: the lock is granted as a whole or not at all. A distributed
    // lock is, also over several names. The local backend takes several
    // names one at a time, holding the first while it waits for the next;
    // its lock context is the context it was given.
    pub atomic: bool,
}

impl NsLockRequest<'_> {
pub(super) async fn lock(&self, lock: &Arc<dyn RWLocker>, ctx: &Ctx, timeout: &DynamicTimeout) -> Result<LockContext> {
        if self.write {
            lock.get_lock(ctx, timeout).await
        } else {
            lock.get_r_lock(ctx, timeout).await
        }
    }
}

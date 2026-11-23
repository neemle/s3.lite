use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_locks::ns_lock_request::NsLockRequest;
use crate::erasure_server_pool_locks::held::Held;
use crate::erasure_server_pool_locks::ns_lock_acquisition::NsLockAcquisition;

// Go stdlib errors: Is, As




// Go ctx.Err(): the context here is a CancellationToken
pub(super) fn context_error(ctx: &Ctx) -> Option<Error> {
    ctx.err().map(Into::into)
}

// context.WithTimeout on a CancellationToken
pub fn ctx_with_timeout(parent: &Ctx, duration: Duration) -> (Ctx, Box<dyn FnOnce() + Send>) {
    let bounded = parent.with_timeout(duration);
    let canceller = bounded.clone();
    (bounded, Box::new(move || canceller.cancel()))
}

// Releases the locks in reverse order.
pub(super) fn release_held(held: Vec<Held>) {
    for lock in held.into_iter().rev() {
        if lock.write {
            lock.lock.unlock_exclusive(lock.lkctx);
        } else {
            lock.lock.r_unlock(lock.lkctx);
        }
    }
}

// getNSLocks acquires every lock of locks, in their order, or none. While it
// holds a lock it waits for the next one only up to nsLockTryTimeout; then it
// releases what it holds in reverse order. It then waits for the lock that
// timed out alone, holding nothing, releases it once it got it, pauses, and
// tries again from the first lock with fresh instances, until the timeout of
// all attempts. So a lock it waits for long never keeps an earlier one from
// others. A non-atomic request can hold some of its own names while it
// waits, so it is not waited for alone; it is retried as before. A wait that
// holds nothing can last for the rest of the timeout. Each lock is taken in
// the context of the one before, so the returned context ends when any
// lease is lost.
pub async fn get_ns_locks(ctx: &Ctx, locks: Vec<NsLockRequest<'_>>, timeout: &DynamicTimeout) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
    let start = std::time::Instant::now();
    NsLockAcquisition { ctx, locks: &locks, timeout, start, deadline: start + timeout.timeout() }.run().await
}

use s3lite_ctx::Ctx;
use crate::erasure_server_pool_locks::held::Held;

// All locks of an attempt, and the context that ends when any of their leases is lost.
pub struct NsLockAttempt {
    pub(super) held: Vec<Held>,
    pub(super) lock_ctx: Ctx,
}

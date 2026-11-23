use crate::*;

// A lock is one resource in one lock table. The resource is the cleaned
// name the lockers see; the domain is the set whose lockers grant it,
// or 0 where every set shares one local table or the pools lock
// applies.
#[derive(Clone)]
pub struct LockEntry {
    pub(super) object_lock_request: ObjectLockRequest,
    pub(super) domain: i64,
    pub(super) resource: String,
}

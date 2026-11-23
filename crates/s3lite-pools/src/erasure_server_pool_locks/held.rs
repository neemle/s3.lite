use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;

// A lock that an acquisition holds.
pub struct Held {
    pub(super) lock: Arc<dyn RWLocker>,
    pub(super) write: bool,
    pub(super) lkctx: LockContext,
}

use crate::locker::NetLocker;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub(super) type LockerSnapshot = (Vec<Option<Arc<dyn NetLocker>>>, String);

// The peers and owner used by the attempt that acquired these slots.
pub(super) struct HeldLock {
    pub(super) snapshot: LockerSnapshot,
    pub(super) slots: Vec<String>,
    pub(super) cancel_refresh: CancellationToken,
}

#[derive(Default)]
pub(crate) struct DRWMutexState {
    pub(super) write_lock: Option<HeldLock>,
    pub(super) read_lock: Option<HeldLock>,
}

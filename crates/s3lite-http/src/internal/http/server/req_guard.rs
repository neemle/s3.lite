use crate::internal::http::server::ConnState::*;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use crate::internal::http::server::active_tracker::ActiveTracker;

// reqGuard - alive from the moment a request is handed to a service until its response is completely written.
pub(super) struct ReqGuard {
    pub(super) tracker: Arc<ActiveTracker>,
}

impl Drop for ReqGuard {
    fn drop(&mut self) {
        if self.tracker.n.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.tracker.notify(StateIdle);
        }
    }
}

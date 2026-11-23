//! PORT OF go-src/internal/dsync/dsync.go (28 lines)
#![warn(unused_must_use)]
use crate::drwmutex::Timeouts;
use crate::locker::NetLocker;
use std::sync::Arc;

// Dsync represents dsync client object which is initialized with
// authenticated clients, used to initiate lock REST calls.
pub struct Dsync {
    // List of rest client objects, one per lock server.
    pub get_lockers: Arc<dyn Fn() -> (Vec<Option<Arc<dyn NetLocker>>>, String) + Send + Sync>,

    // Timeouts to apply.
    pub timeouts: Timeouts,
}

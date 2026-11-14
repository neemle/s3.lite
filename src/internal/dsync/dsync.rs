//! PORT OF go-src/internal/dsync/dsync.go (28 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Dsync represents dsync client object which is initialized with
// authenticated clients, used to initiate lock REST calls.
pub struct Dsync {
    // List of rest client objects, one per lock server.
    pub GetLockers: Arc<dyn Fn() -> (Vec<Option<Arc<dyn NetLocker>>>, String) + Send + Sync>,

    // Timeouts to apply.
    pub Timeouts: Timeouts,
}

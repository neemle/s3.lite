//! s3lite-namespace-locks: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod local_locker;
pub use local_locker::*;
pub mod local_locker_gen;
pub use local_locker_gen::*;
pub mod namespace_lock;
pub use namespace_lock::*;
pub mod shared_lock;
pub use shared_lock::*;

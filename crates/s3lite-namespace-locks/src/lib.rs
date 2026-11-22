//! s3lite-namespace-locks: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::cmd::*;

pub mod local_locker_gen;
pub use local_locker_gen::*;
pub mod shared_lock;

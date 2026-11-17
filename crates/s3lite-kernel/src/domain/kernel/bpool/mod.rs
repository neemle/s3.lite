//! Go package `internal/bpool`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod bpool;
pub use bpool::*;
mod pool;
pub use pool::*;

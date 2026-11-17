//! Go package `internal/store`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod batch;
pub use batch::*;
mod queuestore;
pub use queuestore::*;
mod store;
pub use store::*;

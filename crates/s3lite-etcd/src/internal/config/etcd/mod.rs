//! Go package `internal/config/etcd`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod etcd;
pub use etcd::*;
mod help;
pub use help::*;

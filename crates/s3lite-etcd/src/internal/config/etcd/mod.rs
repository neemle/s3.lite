//! Go package `internal/config/etcd`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod etcd;
pub use etcd::*;
mod help;
pub use help::*;

#[cfg(test)]
mod endpoint_tests;
#[cfg(test)]
mod subsystem_tests;

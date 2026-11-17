//! Go package `internal/deadlineconn`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod deadlineconn;
pub use deadlineconn::*;

//! Go package `internal/init`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod init;
pub use init::*;

//! Go package `internal/once`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod init;
pub use init::*;
mod singleton;
pub use singleton::*;

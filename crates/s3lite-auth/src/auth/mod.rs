//! Go package `internal/auth`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod credentials;
pub use credentials::*;

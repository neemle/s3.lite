//! Go package `internal/bucket/versioning`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod error;
pub use error::*;
mod versioning;
pub use versioning::*;

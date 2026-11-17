//! Go package `internal/hash/sha256`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod sh256;
pub use sh256::*;

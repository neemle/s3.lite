//! Go package `internal/config/storageclass`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod help;
pub use help::*;
mod legacy;
pub use legacy::*;
mod storage_class;
pub use storage_class::*;

//! Go package `internal/s3select/simdj`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod errors;
pub use errors::*;
mod reader;
pub use reader::*;
mod record;
pub use record::*;

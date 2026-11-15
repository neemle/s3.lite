//! Go package `internal/s3select/parquet`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod args;
pub use args::*;
mod errors;
pub use errors::*;
#[cfg(feature = "parquet")]
mod reader;
#[cfg(feature = "parquet")]
pub use reader::*;

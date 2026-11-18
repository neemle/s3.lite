//! Go package `internal/s3select/parquet`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod args;
pub(crate) use args::*;
mod errors;
pub(crate) use errors::*;
mod reader;
pub(crate) use reader::*;

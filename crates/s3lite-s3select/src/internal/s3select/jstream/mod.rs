//! Go package `internal/s3select/jstream`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod decoder;
pub use decoder::*;
mod errors;
pub(crate) use errors::*;
pub mod scanner;
pub use scanner::*;
mod scratch;

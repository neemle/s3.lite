//! Go package `internal/s3select/jstream`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod decoder;
pub(crate) use decoder::*;
mod errors;
#[cfg(test)]
pub(crate) use errors::*;
pub(crate) mod scanner;
mod scratch;
#[cfg(test)]
mod corner_tests;

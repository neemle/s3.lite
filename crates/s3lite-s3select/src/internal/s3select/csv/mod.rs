//! Go package `internal/s3select/csv`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod args;
pub(crate) use args::*;
mod errors;
mod reader;
pub(crate) use reader::*;
mod record;
pub(crate) use record::*;
mod recordtransform;
#[cfg(test)]
pub(crate) use recordtransform::*;

#[cfg(test)]
mod recordtransform_tests;

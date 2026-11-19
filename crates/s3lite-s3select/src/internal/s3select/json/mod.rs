//! Go package `internal/s3select/json`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod args;
pub(crate) use args::*;
mod errors;
pub(crate) use errors::*;
mod preader;
pub(crate) use preader::*;
mod reader;
pub(crate) use reader::*;
mod record;
pub(crate) use record::*;

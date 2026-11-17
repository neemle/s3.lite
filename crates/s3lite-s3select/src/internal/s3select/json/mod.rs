//! Go package `internal/s3select/json`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod args;
pub use args::*;
mod errors;
pub use errors::*;
mod preader;
pub use preader::*;
mod reader;
pub use reader::*;
mod record;
pub use record::*;

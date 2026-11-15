//! Go package `internal/s3select/jstream`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod decoder;
pub use decoder::*;
mod errors;
pub use errors::*;
mod scanner;
pub use scanner::*;
mod scratch;
pub use scratch::*;

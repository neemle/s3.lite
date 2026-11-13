//! Go package `internal/config/lambda/target`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod lazyinit;
pub use lazyinit::*;
mod webhook;
pub use webhook::*;

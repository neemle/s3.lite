//! Go package `internal/config/browser`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod browser;
pub use browser::*;
mod help;
pub use help::*;

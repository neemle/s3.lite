//! Go package `internal/event`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod target;
pub use s3lite_bucket_rules::internal::event::*;
mod targetlist;
pub use targetlist::*;

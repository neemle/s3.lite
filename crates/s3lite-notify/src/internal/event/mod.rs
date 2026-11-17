//! Go package `internal/event`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub mod target;
pub use s3lite_bucket_rules::internal::event::*;
mod targetlist;
pub use targetlist::*;

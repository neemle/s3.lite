//! Files are glob re-exported into one namespace.
#![warn(unused_must_use)]

pub mod target;
pub use s3lite_bucket_rules::internal::event::*;
mod targetlist;
pub use targetlist::*;

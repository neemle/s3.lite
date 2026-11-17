//! Go package `internal/etag`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod etag;
pub use etag::*;
mod reader;
pub use reader::*;

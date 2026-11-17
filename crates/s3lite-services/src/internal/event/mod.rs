//! Go package `internal/event`: the vocabulary lives in `s3lite-bucket-rules`, the targets and the target list in
//! `s3lite-notify`; both are re-exported here under the old paths.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub use s3lite_notify::internal::event::*;

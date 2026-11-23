//! PORT OF go-src/cmd/bucket-metadata-sys.go (897 lines)

#![warn(unused_must_use)]

mod bucket_metadata;

pub use bucket_metadata::{new_bucket_metadata_sys, new_bucket_metadata_sys_over};

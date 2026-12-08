//! The reference package `internal/bucket`: facade over the crates that own the rule engines
//! (s3lite-bucket-rules) and the bandwidth monitor (s3lite-kernel).
#![warn(unused_must_use)]

pub use s3lite_kernel::internal::bucket::bandwidth;
pub use s3lite_bucket_rules::internal::bucket::{cors, encryption, lifecycle, object, replication, versioning};

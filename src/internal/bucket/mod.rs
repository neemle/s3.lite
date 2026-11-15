//! Go package `internal/bucket`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub use s3lite_kernel::internal::bucket::bandwidth;
pub use crate::domain::bucket_rules::cors;
pub mod encryption;
pub mod lifecycle;
pub mod object;
pub use crate::domain::bucket_rules::replication;
pub use crate::domain::bucket_rules::versioning;

//! Go package `internal/bucket` (everything except `bandwidth`, which lives in `s3lite-kernel`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub use crate::domain::bucket_rules::cors;
pub mod encryption;
pub mod lifecycle;
pub mod object;
pub use crate::domain::bucket_rules::replication;
pub use crate::domain::bucket_rules::versioning;

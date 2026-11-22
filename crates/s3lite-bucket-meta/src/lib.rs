//! s3lite-bucket-meta: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_service_core::cmd::*;

pub mod bucket_encryption;
pub use bucket_encryption::*;
pub mod bucket_metadata_replication;
pub use bucket_metadata_replication::*;
pub mod bucket_metadata_sys;
pub use bucket_metadata_sys::*;
pub mod bucket_object_lock;
pub use bucket_object_lock::*;
pub mod bucket_policy;
pub use bucket_policy::*;
pub mod bucket_quota;
pub use bucket_quota::*;
pub mod bucket_versioning;
pub use bucket_versioning::*;
pub mod policy_strict;
pub use policy_strict::*;

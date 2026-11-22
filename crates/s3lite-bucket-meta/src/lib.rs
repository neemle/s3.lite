//! s3lite-bucket-meta: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use s3lite_service_core::cmd::*;

mod bucket_encryption;
pub use bucket_encryption::*;
mod bucket_metadata_replication;
pub use bucket_metadata_replication::*;
mod bucket_metadata_sys;
pub use bucket_metadata_sys::*;
mod bucket_object_lock;
pub use bucket_object_lock::*;
mod bucket_policy;
pub use bucket_policy::*;
mod bucket_quota;
pub use bucket_quota::*;
mod bucket_versioning;
pub use bucket_versioning::*;
mod policy_strict;
pub use policy_strict::*;

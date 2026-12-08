//! s3lite-bucket-meta (rank R7): Bucket metadata and the per-bucket configuration systems (metadata cache, policy, object lock, quota, versioning, encryption)
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, hostnet::*, layout::*, locking::*, misc::*, reserved::*, usage::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod bucket_metadata;
pub mod bucket_metadata_sys;
pub use bucket_metadata_sys::*;
pub mod bucket_metadata_replication;
pub use bucket_metadata_replication::*;
pub mod bucket_policy;
pub use bucket_policy::*;
pub mod bucket_quota;
pub use bucket_quota::*;
pub mod bucket_versioning;
pub use bucket_versioning::*;
pub mod bucket_object_lock_sys;
pub use bucket_object_lock_sys::*;
pub mod ports_impl;
pub use ports_impl::concrete_bucket_metadata_sys;
pub mod bucket_encryption;
pub use bucket_encryption::*;

pub(crate) mod lowered;
pub use lowered::*;

#[cfg(test)]
mod bucket_meta_tests;
#[cfg(test)]
mod bucket_metadata_store_tests;

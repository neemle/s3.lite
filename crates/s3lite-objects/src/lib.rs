//! s3lite-objects (rank R7): Object engine of one erasure set: ErasureObjects (get/put/delete/copy, multipart, healing of objects, metacache blocks) over the drives of a set
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their port layout and find the names of the
//! core `cmd` namespace through the environment below; the core reaches this crate only through the traits of `s3lite-ports::hubs`
//! (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, erasure::*, hostnet::*, ilm::*, layout::*, locking::*, misc::*,
    replication::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
#[cfg(test)]
use s3lite_batch::*;
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_scanner::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod erasure;
pub use erasure::*;
pub mod erasure_common;
pub mod erasure_object;
pub use erasure_object::*;
pub mod erasure_healing;
pub use erasure_healing::*;
pub mod metacache_set;
pub use metacache_set::*;
pub mod metacache_walk;
pub use metacache_walk::*;
pub mod replica_content;
pub use replica_content::*;
pub mod erasure_version_purge;
pub mod object_layer_deps;
#[cfg(test)]
mod delete_all_errors_tests;
#[cfg(test)]
mod object_layer_deps_tests;
pub use object_layer_deps::*;
pub mod erasure_audit;
pub use erasure_audit::*;
pub mod object_tag_revision;
#[cfg(test)]
mod object_tag_revision_tests;
pub use object_tag_revision::*;
pub mod delete_all_errors;
pub use delete_all_errors::*;
pub mod expiry_lock_check;
#[cfg(test)]
mod expiry_lock_check_tests;
pub use expiry_lock_check::*;
pub mod restore_generation;
#[cfg(test)]
mod restore_generation_tests;
pub use restore_generation::*;
pub mod restore_generation_key;
pub use restore_generation_key::*;
pub mod object_version_revision;
#[cfg(test)]
mod object_version_revision_tests;
pub use object_version_revision::*;
pub mod erasure_delete_all;

#[cfg(test)]
mod shard_distribution_tests;

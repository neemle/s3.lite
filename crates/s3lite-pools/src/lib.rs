//! s3lite-pools (rank R7): Object layer engine: erasure sets and server pools (placement, decommission, rebalance, consistency), objects, multipart and healing on top of the erasure crate, listing over the metacache
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_ports::hubs::iam::*;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*,
    replication::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
use s3lite_service_core::domain::types::erasure_errors::*;
use s3lite_service_core::domain::types::format_meta::*;
use s3lite_service_core::domain::types::hasher::*;
use s3lite_service_core::domain::types::last_minute::*;
use s3lite_service_core::domain::types::typed_errors::*;
use s3lite_service_core::domain::types::batch_job_common_types::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub mod cmd {
    pub use super::*;
}

pub mod erasure;
pub use erasure::*;
pub mod erasure_common;
pub use erasure_common::*;
pub mod erasure_healing;
pub use erasure_healing::*;
pub mod erasure_multipart;
pub use erasure_multipart::*;
pub mod erasure_multipart_listing;
pub use erasure_multipart_listing::*;
pub mod erasure_object;
pub use erasure_object::*;
pub mod erasure_purge_records;
pub use erasure_purge_records::*;
pub mod erasure_server_pool;
pub use erasure_server_pool::*;
pub mod erasure_server_pool_consistency;
pub use erasure_server_pool_consistency::*;
pub mod erasure_server_pool_decom;
pub use erasure_server_pool_decom::*;
pub mod erasure_server_pool_delete_all;
pub use erasure_server_pool_delete_all::*;
pub mod erasure_server_pool_lifecycle;
pub use erasure_server_pool_lifecycle::*;
pub mod erasure_server_pool_locks;
pub use erasure_server_pool_locks::*;
pub mod erasure_server_pool_migration;
pub use erasure_server_pool_migration::*;
pub mod erasure_server_pool_rebalance;
pub use erasure_server_pool_rebalance::*;
pub mod erasure_server_pool_tier_ownership;
pub use erasure_server_pool_tier_ownership::*;
pub mod erasure_sets;
pub use erasure_sets::*;
pub mod erasure_version_purge;
pub use erasure_version_purge::*;
pub mod metacache_server_pool;
pub use metacache_server_pool::*;
pub mod metacache_set;
pub use metacache_set::*;
pub mod metacache_walk;
pub use metacache_walk::*;
pub mod prepare_storage;
pub use prepare_storage::*;
pub mod replica_content;
pub use replica_content::*;
pub mod replication_trust;
pub use replication_trust::*;
pub mod restore_attempt;
pub use restore_attempt::*;
pub mod restore_stage;
pub use restore_stage::*;
pub mod global_heal;
pub use global_heal::*;
pub mod background_newdisks_heal_ops;
pub use background_newdisks_heal_ops::*;
pub mod object_layer_deps;
pub use object_layer_deps::*;
pub mod peer_s3_client;
pub use peer_s3_client::*;
pub mod xl_storage_host;
pub use xl_storage_host::*;

pub(crate) mod lowered;
pub use lowered::*;
pub mod prefix_usage;
pub use prefix_usage::*;
pub mod hub_ports;
pub use hub_ports::*;
pub mod erasure_server_pool_decom_gen;
pub use erasure_server_pool_decom_gen::*;
pub mod erasure_server_pool_rebalance_gen;
pub use erasure_server_pool_rebalance_gen::*;

#[cfg(test)]
mod tests;

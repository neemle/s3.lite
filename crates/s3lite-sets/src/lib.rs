//! s3lite-sets (rank R7): Erasure sets of a pool: the drives of one pool grouped in sets, hashing of objects to sets, format and healing of drives, the peer clients of the bucket calls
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
use s3lite_xl_storage::host::XlStorageHost;
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, ilm::*, layout::*, locking::*, misc::*,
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
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub use s3lite_objects::*;
pub use s3lite_multipart::*;
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod erasure_sets;
pub use erasure_sets::*;
pub mod prepare_storage;
pub use prepare_storage::*;
pub mod prepare_storage_tests;
pub use prepare_storage_tests::*;
pub mod peer_s3_client;
pub use peer_s3_client::*;
pub(crate) mod lowered;
pub use lowered::*;
pub mod xl_storage_host;
pub use xl_storage_host::*;
pub mod metacache_host;
pub mod listing_trigger;
pub use listing_trigger::*;
pub mod object_layer_wiring;
pub use object_layer_wiring::*;
pub mod background_newdisks_heal_ops;
pub use background_newdisks_heal_ops::*;
pub mod metacache_trash;
pub use metacache_trash::*;
pub mod monitor_intervals;
pub use monitor_intervals::*;

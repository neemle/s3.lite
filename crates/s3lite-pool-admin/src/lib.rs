//! s3lite-pool-admin (rank R7): Administration of the server pools in the background: decommission and rebalance of pools, the healing of drives and sets, the heal of fresh drives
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
use s3lite_metacache::cmd::*;
use s3lite_rpc_client::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, erasure::*, hostnet::*, ilm::*, layout::*, locking::*, misc::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_pool_listing::*;
#[cfg(test)]
#[cfg(test)]
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod global_heal;
pub use global_heal::*;
pub(crate) mod lowered;
pub use lowered::*;
pub mod pool_decommission;
pub use pool_decommission::*;
pub mod pool_rebalance;
pub use pool_rebalance::*;
pub mod pool_engine;
pub use pool_engine::*;
pub mod context_error;
pub use context_error::*;
pub mod erasure_server_pool_delete_all;
pub use erasure_server_pool_delete_all::*;

#[cfg(test)]
#[path = "pool_admin_tests/fixtures.rs"]
mod pool_admin_test_support;
#[cfg(test)]
mod pool_engine_tests;

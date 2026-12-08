//! s3lite-ilm (rank R7): Information lifecycle management: bucket lifecycle (expiry and transition state), restore of transitioned objects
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
    api_errors::*, hostnet::*, ilm::*, layout::*, locking::*, misc::*, reserved::*, usage::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_heal::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub mod ilm_ports;
pub use ilm_ports::*;
pub(crate) mod prelude {
    
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod bucket_lifecycle;
pub use bucket_lifecycle::*;
pub mod bucket_lifecycle_audit;
pub use bucket_lifecycle_audit::*;
pub mod restore_capability;
pub use restore_capability::*;

pub(crate) mod lowered;
pub use lowered::*;

pub mod lifecycle_actions;
pub use lifecycle_actions::*;
pub mod expiry_batch;
pub use expiry_batch::*;

#[cfg(test)]
mod debug_log_tests;

#[cfg(test)]
mod slots_tests;
#[cfg(test)]
mod ilm_events_tests;
#[cfg(test)]
mod ilm_objects_tests;
#[cfg(test)]
mod expiry_paths_tests;
#[cfg(test)]
mod worker_paths_tests;
#[cfg(test)]
mod tier_paths_tests;
#[cfg(test)]
mod ownership_pools_tests;
#[cfg(test)]
mod restore_paths_tests;
#[cfg(test)]
mod lifecycle_metadata_tests;
#[cfg(test)]
mod lifecycle_audit_tests;

//! s3lite-scanner (rank R7): Data scanner: the namespace scan, data usage cache and usage accounting, scanner metrics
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
    api_errors::*, hostnet::*, ilm::*, layout::*, locking::*, misc::*, reserved::*, usage::*, usage_cache::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod data_scanner;
pub use data_scanner::*;
pub mod data_scanner_metric;
pub use data_scanner_metric::*;
pub mod data_usage;
pub use data_usage::*;
pub mod data_usage_cache;
pub use data_usage_cache::*;
pub mod data_usage_utils;
pub use data_usage_utils::*;

pub(crate) mod lowered;
pub use lowered::*;

pub mod xl_storage;
pub use xl_storage::*;

#[cfg(test)]
mod usage_cache_tests;
#[cfg(test)]
mod scanner_objects_tests;
#[cfg(test)]
mod scanner_drive_tests;
#[cfg(test)]
mod scanner_pools_tests;
#[cfg(test)]
mod scanner_buckets_tests;
#[cfg(test)]
mod scanner_metadata_tests;
#[cfg(test)]
mod scanner_events_tests;

//! s3lite-config-svc (rank R7): the configuration service: config.json load, migrate, the config applier that writes the process settings (DOS-114)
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
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_client::restore_capability::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, hostnet::*, layout::*, locking::*, misc::*, reserved::*, usage::*,
};
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::domain::kernel::dynamic_timeouts::*;
use s3lite_bucket_types::*;
use s3lite_kernel::fan_out::*;
use s3lite_locks::*;
use s3lite_metrics_types::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub mod cmd {
    pub use super::*;
}

pub mod config;
pub use config::*;
pub mod config_current;
pub use config_current::*;

pub(crate) mod lowered;
pub use lowered::*;

#[cfg(test)]
mod log_callbacks_tests;

#[cfg(test)]
mod config_storage_fixture_tests;
#[cfg(test)]
mod config_storage_conditions_tests;

#[cfg(test)]
mod config_persistence_tests;

#[cfg(test)]
mod config_migration_tests;

#[cfg(test)]
mod config_environment_tests;

#[cfg(test)]
static HELP_REGISTRY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

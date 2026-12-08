//! s3lite-tier: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_types::reloc::usage::*;
pub use s3lite_service_core::cmd::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

mod tier;
pub use tier::*;
mod tier_gen;
mod tier_last_day_stats;
mod tier_last_day_stats_gen;
mod tier_sweeper;
#[cfg(test)]
mod tier_sweeper_tests;
pub use tier_sweeper::*;
mod warm_backend;
pub use warm_backend::*;
mod warm_backend_objstore;

pub(crate) mod lowered;
pub use lowered::*;
pub mod warm_backend_azure;
pub mod warm_backend_gcs;
pub mod warm_backend_remote;
pub use warm_backend_remote::*;
pub mod warm_backend_s3;

#[cfg(test)]
mod credentials_tests;

#[cfg(test)]
mod sweeper_tests;

#[cfg(test)]
mod tier_slot_tests;

#[cfg(test)]
mod warm_backends_tests;
#[cfg(test)]
mod tier_transport_tests;
#[cfg(test)]
mod vendor_idents_tests;

//! s3lite-site-repl (rank R7): Site replication: the replicated site group, IAM and bucket metadata forwarding, resync and the heal loop
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_ports::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::{
    api_errors::*, iam::*, locking::*, misc::*,
    replication::*,
};
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_service_core::cmd::*;
use s3lite_iam::*;
use s3lite_service_core::{admin_types, internal, pkg, s3_client};
pub use s3lite_site_repl_metrics::*;
mod prelude {
    pub use s3lite_service_core::prelude::*;
}
pub mod site_replication;
pub use site_replication::*;

pub mod sr_deps_ports;
pub use sr_deps_ports::*;
pub mod site_replication_metadata;
pub use site_replication_metadata::*;

#[cfg(test)]
mod site_resync_metrics_tests;

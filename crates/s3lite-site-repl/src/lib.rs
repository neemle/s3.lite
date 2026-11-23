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
mod prelude {
    pub use s3lite_service_core::prelude::*;
}
pub mod site_replication;
pub use site_replication::*;
pub mod site_replication_metadata;
pub(crate) use site_replication_metadata::*;
pub mod site_replication_metrics;
pub use site_replication_metrics::*;
pub mod site_replication_metrics_gen;
pub mod site_replication_utils;
pub mod site_replication_utils_gen;

pub mod sr_deps_ports;
pub use sr_deps_ports::*;

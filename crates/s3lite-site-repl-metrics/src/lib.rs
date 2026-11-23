//! s3lite-site-repl-metrics (rank R7): Site replication metrics: the status of site replication per peer and bucket, its summaries and the generated codecs of the metric types, and the helpers for names and states of replicated items
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
// The name environment below is a shim of the Go-port layout (explicit imports: DOS-94); most of it is used by the tests only.
#![allow(unused_imports)]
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
pub mod site_replication_metrics;
pub use site_replication_metrics::*;
pub mod site_replication_metrics_gen;
pub mod site_replication_utils;
pub mod site_replication_utils_gen;


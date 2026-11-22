//! s3lite-server-config: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_ports::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_etcd::cmd::*;
use s3lite_types::reloc::misc::*;
use s3lite_service_core::cmd::*;

mod config;
pub use config::*;
mod config_current;
pub use config_current::*;
mod config_migrate;
mod config_versions;
mod etcd;
pub use etcd::*;

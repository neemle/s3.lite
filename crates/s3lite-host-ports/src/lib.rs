//! s3lite-host-ports (rank R5): the ports of the node that every service takes instead of the process state (DOS-106).
//!
//! * [`HostPorts`]: a `Copy` bundle of references to the facts of the node (identity, deployment mode, transport, topology),
//!   the snapshots of the reloadable settings (site, API, storage class, drives, server configuration, compression), the KMS,
//!   the TLS material, the configuration directories, the listener options, the configuration store, the drive tuning, the
//!   bucket DNS store slot, the clock and the randomness.
//! * the narrow access traits behind it ([`access`]) and the API configuration values with their ports ([`api_config`]).
//! * the implementations that are plain data ([`plain`]) and [`HostBed`], which builds a `HostPorts` for a test without any
//!   process state (a manual clock, a seeded generator, fixed facts, settings cells the test writes).
//!
//! The process state of the server (`s3lite-service-core`) implements the traits over its cells and builds `HostPorts`
//! over them; engine crates below it take `HostPorts` and need not name the state.
#![warn(unused_must_use)]

pub mod access;
pub mod api_config;
pub mod bed;
pub mod config_dir;
pub mod host;
pub mod hub_any;
pub mod plain;
pub mod replication_pool_opts;

pub use access::*;
pub use api_config::*;
pub use bed::*;
pub use config_dir::ConfigDir;
pub use host::*;
pub use hub_any::*;
pub use plain::*;
pub use replication_pool_opts::*;

#[cfg(test)]
mod bed_tests;

#[cfg(test)]
mod api_config_tests;

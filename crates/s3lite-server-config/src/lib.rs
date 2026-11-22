//! s3lite-server-config: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod config;
pub use config::*;
pub mod config_common;
pub use config_common::*;
pub mod config_current;
pub use config_current::*;
pub mod config_migrate;
pub use config_migrate::*;
pub mod config_versions;
pub use config_versions::*;
pub mod etcd;
pub use etcd::*;
pub mod internal;

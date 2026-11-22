//! s3lite-tier: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_types::reloc::usage::*;
use s3lite_service_core::cmd::*;

pub mod tier;
pub use tier::*;
pub mod tier_gen;
pub mod tier_last_day_stats;
pub mod tier_last_day_stats_gen;
pub mod tier_sweeper;
pub use tier_sweeper::*;
pub mod warm_backend;
pub use warm_backend::*;
pub mod warm_backend_objstore;

//! s3lite-tier: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace (services split).
use s3lite_ports::cmd::*;
use s3lite_xl_storage::cmd::*;
use s3lite_types::reloc::usage::*;
use s3lite_service_core::cmd::*;

mod tier;
pub use tier::*;
mod tier_gen;
mod tier_last_day_stats;
mod tier_last_day_stats_gen;
mod tier_sweeper;
pub use tier_sweeper::*;
mod warm_backend;
pub use warm_backend::*;
mod warm_backend_objstore;

//! s3lite-scanner (rank R7): Data scanner: the namespace scan, data usage cache and usage accounting, scanner metrics
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
pub use s3lite_service_core::cmd::*;
pub use s3lite_heal::*;
pub use s3lite_ilm::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kms_go};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub(crate) mod prelude {
    
}
/// The old `crate::cmd::...` paths of the moved stems.
pub(crate) mod cmd {
    pub use super::*;
}

pub mod data_scanner;
pub use data_scanner::*;
pub mod data_scanner_metric;
pub use data_scanner_metric::*;
pub mod data_usage;
pub use data_usage::*;
pub mod data_usage_cache;
pub use data_usage_cache::*;
pub mod data_usage_utils;
pub use data_usage_utils::*;

pub(crate) mod lowered;
pub use lowered::*;

pub mod xl_storage;
pub use xl_storage::*;

//! s3lite-storage-host: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod lock_rest_client;
pub use lock_rest_client::*;
pub mod metacache_peer;
pub use metacache_peer::*;
pub mod prepare_storage;
pub use prepare_storage::*;
#[cfg(test)]
mod prepare_storage_tests;
pub mod storage_rest_client;
pub use storage_rest_client::*;
pub mod xl_storage;
pub use xl_storage::*;
pub mod xl_storage_disk_id_check;
pub use xl_storage_disk_id_check::*;
pub mod xl_storage_host;
pub use xl_storage_host::*;

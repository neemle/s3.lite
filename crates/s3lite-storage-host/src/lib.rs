//! s3lite-storage-host: part of the services split (see spec "Services split map").
#![warn(unused_must_use)]
#![recursion_limit = "256"]

pub mod lock_rest_client;
pub use lock_rest_client::*;
pub mod storage_rest_client;
pub use storage_rest_client::*;
pub mod xl_storage_disk_id_check;
pub use xl_storage_disk_id_check::*;

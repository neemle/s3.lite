//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
#[cfg(test)]
use s3lite_types::cmd::DiskInfo;
#[cfg(test)]
use s3lite_types::cmd::endpoint::new_endpoint;
#[cfg(test)]
use s3lite_types::cmd::storage_errors::StorageError;
#[cfg(test)]
use s3lite_types::domain::types::typed_errors::PeerError;
#[cfg(test)]
use crate::host::XlStorageHost;

pub(crate) mod is_dir_empty_linux;
pub(crate) mod os_instrumented;
pub(crate) mod os_readdir_common;
pub(crate) mod os_reliable;
pub(crate) mod os_rename_linux;
pub(crate) mod os_rename_nolinux;
pub(crate) mod os_unix;
pub mod xl_storage;
pub mod xl_storage_disk_id_check;
pub(crate) mod xl_storage_noatime_supported;

#[cfg(test)]
mod is_dir_empty_linux_tests;
#[cfg(test)]
mod os_instrumented_tests;
#[cfg(test)]
mod os_reliable_tests;
#[cfg(test)]
mod os_unix_tests;

pub use is_dir_empty_linux::*;
pub use os_instrumented::*;
pub use os_readdir_common::*;
pub use os_reliable::*;
pub use os_unix::*;
pub use xl_storage::*;
pub use xl_storage_disk_id_check::*;
pub use xl_storage_noatime_supported::*;

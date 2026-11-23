//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
use anyhow::anyhow;
use s3lite_types::cmd::{DiskInfo, endpoint};
use s3lite_types::cmd::endpoint::new_endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::PeerError;
use s3lite_types::prelude::Error;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_sysio::fsmode::FileMode;
use crate::host::{NsScanRequest, WalkDirWriter, XlStorageHost};
use s3lite_types::reloc::erasure::WalkDirOptions;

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

pub use is_dir_empty_linux::*;
pub use os_instrumented::*;
pub use os_readdir_common::*;
pub use os_reliable::*;
pub(crate) use os_rename_linux::*;
pub(crate) use os_rename_nolinux::*;
pub use os_unix::*;
pub use xl_storage::*;
pub use xl_storage_disk_id_check::*;
pub use xl_storage_noatime_supported::*;

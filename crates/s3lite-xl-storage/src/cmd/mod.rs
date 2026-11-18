//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_types::reloc::{
    erasure::*, misc::*, usage_cache::*, xl_consts::*,
};
use s3lite_ports::cmd::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_sysio::fsmode::FileMode;
use crate::host::{NsScanRequest, WalkDirWriter, XlStorageHost};
use s3lite_types::reloc::erasure::WalkDirOptions;
use crate::format_identity::*;
use crate::support::*;

pub(crate) mod is_dir_empty_linux;
pub(crate) mod os_dirent_ino;
pub(crate) mod os_dirent_namelen_linux;
pub mod os_instrumented;
pub(crate) mod os_readdir_common;
pub(crate) mod os_reliable;
pub(crate) mod os_rename_linux;
pub(crate) mod os_rename_nolinux;
pub(crate) mod os_unix;
pub(crate) mod osmetric_string;
pub(crate) mod storagemetric_string;
pub mod xl_storage;
pub mod xl_storage_disk_id_check;
pub(crate) mod xl_storage_noatime_supported;

pub use is_dir_empty_linux::*;
pub(crate) use os_dirent_ino::*;
pub(crate) use os_dirent_namelen_linux::*;
pub use os_instrumented::*;
pub use os_readdir_common::*;
pub use os_reliable::*;
pub(crate) use os_rename_linux::*;
pub(crate) use os_rename_nolinux::*;
pub use os_unix::*;
pub(crate) use storagemetric_string::*;
pub use xl_storage::*;
pub use xl_storage_disk_id_check::*;
pub use xl_storage_noatime_supported::*;

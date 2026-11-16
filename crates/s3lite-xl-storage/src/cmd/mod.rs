//! Layered `cmd` namespace of this crate (technique E3 of the workspace split plan): the Go package `cmd` is one
//! namespace, so the moved stems keep their `use super::*;` and find the names of the lower crates and of the relocated
//! items here, exactly as they found them in the monolith.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

// Names the stems of this crate used to get from sibling stems of `cmd` that live in lower crates (private `use`:
// visible to the child modules through their `use super::*`, not re-exported).
use s3lite_types::cmd::*;
use s3lite_types::domain::types::*;
use s3lite_types::reloc::{
    api_errors::*, api_shapes::*, erasure::*, hostnet::*, iam::*, ilm::*, layout::*, locking::*, misc::*, readers::*,
    replication::*, reserved::*, usage::*, usage_cache::*, xl_consts::*,
};
use s3lite_ports::cmd::*;
use s3lite_gostd::vendor::msgp;
use s3lite_kernel::domain::kernel::hostaddr::*;
use s3lite_kernel::domain::kernel::miscutil::*;
use s3lite_kernel::domain::kernel::objnames::*;
use s3lite_kernel::domain::kernel::pathjoin::pathJoin;
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
use s3lite_sysio::fsmode::FileMode;
use crate::host::{NsScanRequest, WalkDirWriter, XlStorageHost};
use s3lite_types::reloc::erasure::WalkDirOptions;
use crate::format_identity::*;
use crate::support::*;

#[cfg(unix)]
pub mod is_dir_empty_linux;
#[cfg(not(unix))]
pub mod is_dir_empty_other;
pub mod os_dirent_fileino;
pub mod os_dirent_ino;
#[cfg(unix)]
pub mod os_dirent_namelen_bsd;
#[cfg(unix)]
pub mod os_dirent_namelen_linux;
pub mod os_instrumented;
#[cfg(any())] // platform-specific (other); not compiled
pub mod os_other;
pub mod os_readdir_common;
pub mod os_reliable;
#[cfg(unix)]
pub mod os_rename_linux;
pub mod os_rename_nolinux;
#[cfg(unix)]
pub mod os_unix;
#[cfg(windows)]
pub mod os_windows;
pub mod osmetric_string;
pub mod storagemetric_string;
pub mod xl_storage;
pub mod xl_storage_disk_id_check;
pub mod xl_storage_noatime_notsupported;
pub mod xl_storage_noatime_supported;

#[cfg(unix)]
pub use is_dir_empty_linux::*;
#[cfg(not(unix))]
pub use is_dir_empty_other::*;
pub use os_dirent_fileino::*;
pub use os_dirent_ino::*;
#[cfg(unix)]
pub use os_dirent_namelen_bsd::*;
#[cfg(unix)]
pub use os_dirent_namelen_linux::*;
pub use os_instrumented::*;
pub use os_readdir_common::*;
pub use os_reliable::*;
#[cfg(unix)]
pub use os_rename_linux::*;
pub use os_rename_nolinux::*;
#[cfg(unix)]
pub use os_unix::*;
#[cfg(windows)]
pub use os_windows::*;
pub use osmetric_string::*;
pub use storagemetric_string::*;
pub use xl_storage::*;
pub use xl_storage_disk_id_check::*;
pub use xl_storage_noatime_notsupported::*;
pub use xl_storage_noatime_supported::*;

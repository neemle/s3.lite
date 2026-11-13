//! Go package `internal/disk`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]

#[cfg(unix)]
mod directio_darwin;
#[cfg(unix)]
pub use directio_darwin::*;
#[cfg(unix)]
mod directio_unix;
#[cfg(unix)]
pub use directio_unix::*;
mod directio_unsupported;
pub use directio_unsupported::*;
mod disk;
pub use disk::*;
#[cfg(unix)]
mod disk_unix;
#[cfg(unix)]
pub use disk_unix::*;
#[cfg(windows)]
mod disk_windows;
#[cfg(windows)]
pub use disk_windows::*;
#[cfg(unix)]
mod fdatasync_linux;
#[cfg(unix)]
pub use fdatasync_linux::*;
#[cfg(unix)]
mod fdatasync_unix;
#[cfg(unix)]
pub use fdatasync_unix::*;
mod fdatasync_unsupported;
pub use fdatasync_unsupported::*;
mod root_disk;
pub use root_disk::*;
#[cfg(unix)]
mod stat_bsd;
#[cfg(unix)]
pub use stat_bsd::*;
#[cfg(any())] // platform-specific (freebsd); not compiled
mod stat_freebsd;
#[cfg(any())] // platform-specific (freebsd); not compiled
pub use stat_freebsd::*;
#[cfg(unix)]
mod stat_linux;
#[cfg(unix)]
pub use stat_linux::*;
mod stat_linux_32bit;
pub use stat_linux_32bit::*;
mod stat_linux_s390x;
pub use stat_linux_s390x::*;
#[cfg(any())] // platform-specific (netbsd); not compiled
mod stat_netbsd;
#[cfg(any())] // platform-specific (netbsd); not compiled
pub use stat_netbsd::*;
#[cfg(any())] // platform-specific (openbsd); not compiled
mod stat_openbsd;
#[cfg(any())] // platform-specific (openbsd); not compiled
pub use stat_openbsd::*;
#[cfg(any())] // platform-specific (solaris); not compiled
mod stat_solaris;
#[cfg(any())] // platform-specific (solaris); not compiled
pub use stat_solaris::*;
#[cfg(windows)]
mod stat_windows;
#[cfg(windows)]
pub use stat_windows::*;
#[cfg(unix)]
mod type_bsd;
#[cfg(unix)]
pub use type_bsd::*;
#[cfg(unix)]
mod type_linux;
#[cfg(unix)]
pub use type_linux::*;
#[cfg(windows)]
mod type_windows;
#[cfg(windows)]
pub use type_windows::*;

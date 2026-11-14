//! Go package `internal/disk`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

#[cfg(target_os = "macos")]
mod directio_darwin;
#[cfg(target_os = "macos")]
pub use directio_darwin::*;
#[cfg(not(any(windows, target_os = "macos", target_os = "openbsd")))]
mod directio_unix;
#[cfg(not(any(windows, target_os = "macos", target_os = "openbsd")))]
pub use directio_unix::*;
#[cfg(any(windows, target_os = "openbsd"))]
mod directio_unsupported;
#[cfg(any(windows, target_os = "openbsd"))]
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
#[cfg(target_os = "linux")]
mod fdatasync_linux;
#[cfg(target_os = "linux")]
pub use fdatasync_linux::*;
#[cfg(any(target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "macos"))]
mod fdatasync_unix;
#[cfg(any(target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "macos"))]
pub use fdatasync_unix::*;
#[cfg(not(any(target_os = "linux", target_os = "netbsd", target_os = "freebsd", target_os = "macos", target_os = "openbsd")))]
mod fdatasync_unsupported;
#[cfg(not(any(target_os = "linux", target_os = "netbsd", target_os = "freebsd", target_os = "macos", target_os = "openbsd")))]
pub use fdatasync_unsupported::*;
mod root_disk;
pub use root_disk::*;
#[cfg(any(target_os = "macos", target_os = "dragonfly"))]
mod stat_bsd;
#[cfg(any(target_os = "macos", target_os = "dragonfly"))]
pub use stat_bsd::*;
#[cfg(any())] // platform-specific (freebsd); not compiled
mod stat_freebsd;
#[cfg(any())] // platform-specific (freebsd); not compiled
pub use stat_freebsd::*;
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
mod stat_linux;
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
pub use stat_linux::*;
#[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "x86")))]
mod stat_linux_32bit;
#[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "x86")))]
pub use stat_linux_32bit::*;
#[cfg(all(target_os = "linux", target_arch = "s390x"))]
mod stat_linux_s390x;
#[cfg(all(target_os = "linux", target_arch = "s390x"))]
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
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "dragonfly", target_os = "openbsd", target_os = "solaris"))]
mod type_bsd;
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "dragonfly", target_os = "openbsd", target_os = "solaris"))]
pub use type_bsd::*;
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
mod type_linux;
#[cfg(all(target_os = "linux", not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86"))))]
pub use type_linux::*;
#[cfg(windows)]
mod type_windows;
#[cfg(windows)]
pub use type_windows::*;
#[cfg(test)]
mod tests;

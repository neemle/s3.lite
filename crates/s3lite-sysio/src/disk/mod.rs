//! Go package `internal/disk`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod directio_unix;
pub use directio_unix::*;
mod disk;
pub use disk::*;
mod disk_unix;
pub use disk_unix::*;
mod fdatasync_linux;
pub use fdatasync_linux::*;
mod root_disk;
pub use root_disk::*;
#[cfg(not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86")))]
mod stat_linux;
#[cfg(not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86")))]
pub use stat_linux::*;
#[cfg(any(target_arch = "arm", target_arch = "x86"))]
mod stat_linux_32bit;
#[cfg(any(target_arch = "arm", target_arch = "x86"))]
pub use stat_linux_32bit::*;
#[cfg(target_arch = "s390x")]
mod stat_linux_s390x;
#[cfg(target_arch = "s390x")]
pub use stat_linux_s390x::*;
#[cfg(not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86")))]
mod type_linux;
#[cfg(not(any(target_arch = "s390x", target_arch = "arm", target_arch = "x86")))]
pub use type_linux::*;
#[cfg(test)]
mod tests;

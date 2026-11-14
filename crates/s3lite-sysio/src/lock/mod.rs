//! Go package `internal/lock`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod lock;
pub use lock::*;
#[cfg(unix)]
mod lock_nix;
#[cfg(unix)]
pub use lock_nix::*;
#[cfg(any())] // platform-specific (solaris); not compiled
mod lock_solaris;
#[cfg(any())] // platform-specific (solaris); not compiled
pub use lock_solaris::*;
#[cfg(windows)]
mod lock_windows;
#[cfg(windows)]
pub use lock_windows::*;
#[cfg(test)]
mod tests;

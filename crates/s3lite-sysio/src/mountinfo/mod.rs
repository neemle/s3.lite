//! Go package `internal/mountinfo`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod mountinfo;
pub use mountinfo::*;
#[cfg(unix)]
mod mountinfo_linux;
#[cfg(unix)]
pub use mountinfo_linux::*;
mod mountinfo_others;
pub use mountinfo_others::*;
#[cfg(windows)]
mod mountinfo_windows;
#[cfg(windows)]
pub use mountinfo_windows::*;
#[cfg(test)]
mod tests;

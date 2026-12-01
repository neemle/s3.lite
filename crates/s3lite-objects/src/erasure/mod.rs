//! PORT OF go-src/cmd/erasure.go (572 lines)

#![warn(unused_must_use)]

pub mod namespace_scan;

mod erasure_objects;
#[cfg(test)]
mod erasure_objects_tests;
mod disk_info;
#[cfg(test)]
mod disk_info_tests;
mod disk_reporter;
mod disk_with_info;
mod disk_tiers;

pub use erasure_objects::ErasureObjects;
pub use disk_info::{disk_err_to_drive_state, get_disks_info, get_storage_info};
pub use crate::erasure::namespace_scan::ScanCycle;


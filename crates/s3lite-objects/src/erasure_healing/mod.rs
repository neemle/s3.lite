//! PORT OF go-src/cmd/erasure-healing.go (1154 lines)

#![warn(unused_must_use)]

pub mod object_heal;

mod constants;
mod object_dangling;
mod heal_entry_fn;
mod heal_listing;
mod entry_healer;
mod erasure_objects;
mod heal_object_dir;
mod heal_meta_error;
mod dangling_evidence;
#[cfg(test)]
mod heal_staging_tests;
#[cfg(test)]
mod object_dangling_tests;
#[cfg(test)]
mod dangling_evidence_tests;
#[cfg(test)]
mod entry_heal_tests;

pub use constants::{HEALING_METRIC_CHECK_ABANDONED_PARTS, HEALING_METRIC_OBJECT};
pub use object_dangling::{
    dangling_meta_errs_count, dangling_part_errs_count, error_equals, is_all_not_found,
    is_all_volume_not_found, is_object_dangling, is_object_dir_dangling,
    object_err_to_drive_state, should_heal_object_on_disk, stat_all_dirs,
};
pub use heal_entry_fn::HealEntryFn;
pub use heal_listing::HealListing;
pub use heal_meta_error::HealMetaError;
pub use crate::erasure_healing::object_heal::HealSubject;
pub use crate::erasure_healing::object_heal::HealTrace;
pub use s3lite_types::reloc::erasure::X_SRV_DATA_MOV;
pub use s3lite_types::reloc::erasure::X_SRV_HEALING;


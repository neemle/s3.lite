//! PORT OF go-src/cmd/erasure-healing-common.go (440 lines)

#![warn(unused_must_use)]

mod common_list;
mod meta_corrupted;
mod constants;
mod parts_audit;
mod parts_check;
#[cfg(test)]
mod tests;

pub use common_list::{
    check_object_with_all_parts, common_e_tag, common_time, count_part_not_success,
    filter_online_disks_inplace, list_online_disks,
};
pub use constants::TIME_SENTINEL;
pub use parts_audit::PartsAudit;

#[cfg(test)]
mod audit_drive_tests;

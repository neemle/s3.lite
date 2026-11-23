//! PORT OF go-src/cmd/erasure-healing-common.go (440 lines)

#![warn(unused_must_use)]

mod common_list;
mod meta_corrupted;
mod constants;
mod parts_audit;
mod parts_check;

pub use common_list::{
    check_object_with_all_parts, common_e_tag, common_time, count_part_not_success,
    filter_online_disks_inplace, list_online_disks,
};
pub(crate) use common_list::{list_object_e_tags, list_object_modtimes};
pub use constants::TIME_SENTINEL;
pub use parts_audit::PartsAudit;

use common_list::{erasure_distribution_reliable};
use meta_corrupted::{drop_corrupt_metas, verify_inline_data};
use parts_check::{PartsCheck};

//! PORT OF go-src/cmd/erasure-metadata-utils.go (381 lines)

#![warn(unused_must_use)]

mod reduce_errs;
mod shuffle_disks;
mod voted;
mod version_source;
mod ignored_errs_list;
mod constants;

pub use reduce_errs::{
    disk_count, read_all_file_info, reduce_common_data_dir, reduce_common_versions, reduce_errs,
    reduce_read_quorum_errs, reduce_write_quorum_errs, shuffle_check_parts,
    shuffle_disks_and_parts_metadata, shuffle_disks_and_parts_metadata_by_index,
    shuffle_parts_metadata, shuffle_with_dist,
};
pub(crate) use reduce_errs::reduce_quorum_errs;
pub use shuffle_disks::{eval_disks, shuffle_disks};
pub use version_source::VersionSource;
pub use ignored_errs_list::IgnoredErrsList;
pub use constants::OBJECT_OP_IGNORED_ERRS;

use voted::{Voted};

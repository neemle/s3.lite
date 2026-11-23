//! PORT OF go-src/cmd/format-erasure.go (720 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod constants;
mod format_erasure_version_detect_erasure;
mod format_erasure_version_detect;
mod format_erasure_v1_erasure;
mod format_erasure_v1;
mod format_erasure_v2_erasure;
mod format_erasure_v2;
mod format_erasure_v3_erasure;
mod format_erasure_v3;
mod format_erasure;
mod format_erasure_2;
mod format_layout;

pub(crate) use constants::{
    FORMAT_BACKEND_ERASURE, FORMAT_BACKEND_ERASURE_SINGLE, FORMAT_ERASURE_VERSION_V1,
    FORMAT_ERASURE_VERSION_V2, FORMAT_ERASURE_VERSION_V3,
};
pub use constants::{
    FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1,
    FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2,
    FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3, OFFLINE_DISK_UUID,
};
pub(crate) use format_erasure_version_detect_erasure::FormatErasureVersionDetectErasure;
pub(crate) use format_erasure_version_detect::FormatErasureVersionDetect;
pub(crate) use format_erasure_v1_erasure::FormatErasureV1Erasure;
pub(crate) use format_erasure_v1::FormatErasureV1;
pub use format_erasure_v2_erasure::FormatErasureV2Erasure;
pub use format_erasure_v2::FormatErasureV2;
pub(crate) use format_erasure_v3_erasure::FormatErasureV3Erasure;
pub use format_erasure_v3::FormatErasureV3;
pub use format_erasure::{
    check_format_erasure_value, check_format_erasure_values, count_errs, format_erasure_migrate,
    format_erasure_migrate_v1_to_v2, format_get_backend_erasure_version, load_format_erasure,
    load_format_erasure_all, new_format_erasure_v3, quorum_unformatted_disks, save_format_erasure,
    should_init_erasure_disks,
};
pub(crate) use format_erasure::write_format_erasure;
pub use format_erasure_2::{
    close_storage_disks, ec_drives_no_config, format_erasure_v3_check,
    get_format_erasure_in_quorum, init_format_erasure, init_storage_disks_with_errors,
    new_heal_format_sets,
};
pub use format_layout::FormatLayout;

use format_erasure_2::{host_warnings};

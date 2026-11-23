use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    FormatLayout, check_format_erasure_value, check_format_erasure_values, close_storage_disks,
    count_errs, ec_drives_no_config, format_erasure_migrate, format_erasure_migrate_v1_to_v2,
    format_erasure_v3_check, format_get_backend_erasure_version, get_format_erasure_in_quorum,
    init_format_erasure, load_format_erasure, load_format_erasure_all, new_format_erasure_v3,
    new_heal_format_sets, quorum_unformatted_disks, save_format_erasure,
    should_init_erasure_disks,
};
use s3lite_testkit::catch_panic;
use std::collections::HashSet;

/// A host whose multipart tree cannot be moved: the drive "is on fire".
pub(super) struct BurningHost;

impl s3lite_erasure::env::EngineHost for BurningHost {
    fn sys_dirs(&self) -> s3lite_kernel::domain::kernel::sysdirs::SysDirs {
        sys()
    }
    fn rename_all(&self, _source: &str, _destination: &str, _base_dir: &str) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("drive is on fire"))
    }
}

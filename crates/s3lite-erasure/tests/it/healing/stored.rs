use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_admin_types::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN, HealScanMode};
use s3lite_erasure::cmd::{
    EncodeSink, MetaTarget, PartsAudit, TIME_SENTINEL, VersionSource, check_object_with_all_parts,
    close_bitrot_writers, count_part_not_success, filter_online_disks_inplace, list_online_disks,
    new_bitrot_writer, new_erasure, read_all_file_info, write_all_metadata,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND, FileInfo,
};
use std::collections::HashMap;
use std::sync::Arc;
use crate::healing::constants::{BUCKET, DATA_DIR, OBJECT};
use crate::healing::disks::Disks;

/// An object of `SIZE` bytes erasure coded onto six drives (shard files under the data dir) with its xl.meta on each.
pub(super) struct Stored {
    pub(super) drives: Vec<Drive>,
    pub(super) disks: Disks,
}

impl Stored {
pub(super) fn part_path(&self, drive: usize) -> std::path::PathBuf {
        self.drives[drive].path(&format!("{BUCKET}/{OBJECT}/{DATA_DIR}/part.1"))
    }
}

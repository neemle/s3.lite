use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    MetaTarget, TIME_SENTINEL, VersionSource, disk_count, object_part_index,
    object_part_index_nums, pick_valid_file_info, read_all_file_info, reduce_common_data_dir,
    reduce_common_versions, shuffle_disks_and_parts_metadata,
    shuffle_disks_and_parts_metadata_by_index, shuffle_parts_metadata, write_all_metadata,
    write_unique_file_info,
};
use s3lite_errkit::ErrMatch;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    FileInfo, InsufficientReadQuorum, ObjectPartInfo, RQErrType, RQ_INCONSISTENT_META,
    RQ_INSUFFICIENT_ONLINE_DRIVES, new_file_info,
};
use s3lite_types::domain::types::ErasureError;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::sync::Arc;

/// Three drives of a 2+1 set that sit at the slots `[3, 1, 2]` (their erasure index) and the version they hold.
pub(super) struct Trio {
    pub(super) _drives: Vec<Drive>,
    pub(super) disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) metas: Vec<FileInfo>,
    pub(super) file_info: FileInfo,
}

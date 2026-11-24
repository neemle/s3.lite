use crate::it_tests::common::*;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::FileInfo;
use std::sync::Arc;

/// Three drives of a 2+1 set that sit at the slots `[3, 1, 2]` (their erasure index) and the version they hold.
pub(super) struct Trio {
    pub(super) _drives: Vec<Drive>,
    pub(super) disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) metas: Vec<FileInfo>,
    pub(super) file_info: FileInfo,
}

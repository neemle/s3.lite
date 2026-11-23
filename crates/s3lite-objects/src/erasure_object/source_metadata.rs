use crate::*;
use crate::prelude::Arc;

// What the quorum read of the source object of a copy produced.
pub(super) struct SourceMetadata {
    pub(super) meta_arr: Vec<FileInfo>,
    pub(super) online_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) file_info: FileInfo,
    pub(super) write_quorum: i64,
}

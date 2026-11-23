use crate::*;
use crate::prelude::Arc;

// The metadata of one cache block as read from the set: the file info, its per-drive copies and the drives that answered.
pub(super) struct BlockFiles {
    pub(super) file_info: FileInfo,
    pub(super) meta_arr: Vec<FileInfo>,
    pub(super) online_disks: Vec<Option<Arc<dyn StorageAPI>>>,
}

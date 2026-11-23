use crate::*;
use crate::prelude::Arc;

// The quorum verified metadata of an object and the disks that serve it.
pub struct ObjectSnapshot<'a> {
    pub file_info: &'a FileInfo,
    pub meta_arr: Vec<FileInfo>,
    pub online_disks: Vec<Option<Arc<dyn StorageAPI>>>,
}

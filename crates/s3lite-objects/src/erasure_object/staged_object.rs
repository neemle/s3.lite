use crate::*;
use crate::prelude::HashMap;
use crate::erasure_object::disk_set::DiskSet;
use crate::erasure_object::inline_buffers::InlineBuffers;

// An object whose data sits in the temporary bucket and whose metadata is prepared for the commit.
pub(super) struct StagedObject {
    pub(super) user_defined: HashMap<String, String>,
    pub(super) file_info: FileInfo,
    pub(super) parts_metadata: Vec<FileInfo>,
    pub(super) online_disks: DiskSet,
    pub(super) inline_buffers: InlineBuffers,
    pub(super) write_quorum: isize,
    pub(super) temp_object: String,
    pub(super) size: i64,
}

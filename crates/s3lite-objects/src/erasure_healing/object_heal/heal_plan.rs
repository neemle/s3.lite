use crate::*;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use crate::erasure_healing::object_heal::disk_list::DiskList;

/// Everything the healing of the parts reads and updates.
pub(super) struct HealPlan {
    pub(super) latest_meta: FileInfo,
    pub(super) parts_metadata: Vec<FileInfo>,
    pub(super) copy_parts_metadata: Vec<FileInfo>,
    pub(super) latest_disks: DiskList,
    pub(super) outdated_disks: DiskList,
    pub(super) disks_to_heal: i64,
    pub(super) data_errs_by_part: HashMap<usize, Vec<i32>>,
    pub(super) erasure: Erasure,
    pub(super) tmp_id: String,
    pub(super) src_data_dir: String,
    pub(super) dst_data_dir: String,
    pub(super) inline_buffers: Vec<Option<Arc<std::sync::Mutex<Vec<u8>>>>>,
}

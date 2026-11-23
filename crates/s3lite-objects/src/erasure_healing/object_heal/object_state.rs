use crate::prelude::*;
use crate::*;
use crate::prelude::HashMap;
use crate::erasure_healing::object_heal::disk_list::DiskList;

/// What the drives hold about the object and the reference version picked from it.
pub(super) struct ObjectState {
    pub(super) parts_metadata: Vec<FileInfo>,
    pub(super) errs: Vec<Option<Error>>,
    pub(super) online_disks: DiskList,
    pub(super) latest_meta: FileInfo,
    pub(super) quorum_e_tag: String,
    pub(super) data_errs_by_disk: HashMap<usize, Vec<i32>>,
    pub(super) data_errs_by_part: HashMap<usize, Vec<i32>>,
}

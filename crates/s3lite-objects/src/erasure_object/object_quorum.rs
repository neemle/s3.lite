use crate::*;
use s3lite_time::Timestamp;
use crate::erasure_object::disk_slots::DiskSlots;

// The metadata that reached read quorum, and the disks that serve it.
#[derive(Default)]
pub(super) struct ObjectQuorum {
    pub(super) file_info: FileInfo,
    pub(super) online_meta: Vec<FileInfo>,
    pub(super) online_disks: DiskSlots,
    pub(super) mod_time: Timestamp,
    pub(super) etag: String,
}

impl ObjectQuorum {
// Whether the metadata of the disk at the index is valid, has similar erasure info
    // as well as a common modtime; if modtime is not possible verify if it has common "etag" at least.
    fn is_consistent(&self, index: usize) -> bool {
        let meta = &self.online_meta[index];
        if !meta.is_valid() || !meta.erasure.equal(&self.file_info.erasure) {
            return false;
        }
        if self.mod_time.is_zero() || self.mod_time == *TIME_SENTINEL {
            return !self.etag.is_empty() && self.file_info.metadata.get("etag").is_some_and(|etag| *etag == self.etag);
        }
        meta.mod_time == self.mod_time
    }

// In all other cases metadata is corrupt, do not read from it.
    pub(super) fn discard_inconsistent(&mut self) {
        filter_online_disks_inplace(&self.file_info, &self.online_meta, &mut self.online_disks);
        for index in 0..self.online_meta.len() {
            if !self.is_consistent(index) {
                self.online_meta[index] = FileInfo::default();
                self.online_disks[index] = None;
            }
        }
    }
}

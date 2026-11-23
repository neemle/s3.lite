use crate::erasure_healing::object_heal::disk_list::DiskList;

/// The drives that miss the latest version, with the count of those that need healing.
pub(super) struct OutdatedDisks {
    pub(super) disks: DiskList,
    pub(super) to_heal_count: i64,
    pub(super) xl_meta_to_heal_count: i64,
}

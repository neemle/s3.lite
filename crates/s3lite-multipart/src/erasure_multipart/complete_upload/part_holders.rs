use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::ObjectPartInfo;
use std::sync::Arc;
use crate::erasure_multipart::parts_quorum::holds;

/// For each listed part, the drives that hold its published upload. A part is readable and repairable only as far as
/// these drives are the ones that commit.
pub(super) struct PartHolders(Vec<Vec<Arc<dyn StorageAPI>>>);

impl PartHolders {
    /// `reports` name the parts in the order of `disks`.
    pub(super) fn of(disks: &[Option<Arc<dyn StorageAPI>>], published: &[ObjectPartInfo], reports: &[Vec<Option<ObjectPartInfo>>]) -> Self {
        let holding = |(index, part): (usize, &ObjectPartInfo)| {
            let held = disks.iter().zip(reports).filter(|(_, report)| holds(report, index, part));
            held.filter_map(|(disk, _)| disk.clone()).collect()
        };
        PartHolders(published.iter().enumerate().map(holding).collect())
    }

    /// Whether every part is held by at least `quorum` of these drives, whatever their order.
    pub(super) fn kept_by(&self, drives: &[Option<Arc<dyn StorageAPI>>], quorum: isize) -> bool {
        self.0.iter().all(|holders| {
            let kept = drives.iter().flatten().filter(|drive| holders.iter().any(|holder| Arc::ptr_eq(holder, drive)));
            kept.count() as isize >= quorum
        })
    }

    /// Whether one of these drives lacks one of the parts.
    pub(super) fn lacked_by(&self, drives: &[Option<Arc<dyn StorageAPI>>]) -> bool {
        let lacks = |drive: &Arc<dyn StorageAPI>, holders: &Vec<Arc<dyn StorageAPI>>| !holders.iter().any(|holder| Arc::ptr_eq(holder, drive));
        drives.iter().flatten().any(|drive| self.0.iter().any(|holders| lacks(drive, holders)))
    }
}

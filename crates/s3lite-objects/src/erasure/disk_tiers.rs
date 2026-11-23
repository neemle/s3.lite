use crate::*;
use crate::prelude::Arc;
use crate::erasure::disk_with_info::DiskWithInfo;

/// The usable disks of a set, grouped by how well they can take work: idle disks first, then scanning ones, then healing ones.
#[derive(Default)]
pub(super) struct DiskTiers {
    pub(super) idle: Vec<DiskWithInfo>,
    pub(super) scanning: Vec<DiskWithInfo>,
    pub(super) healing: Vec<DiskWithInfo>,
    pub(super) healing_count: i32,
}

impl DiskTiers {
pub(super) fn add(&mut self, disk: &Option<Arc<dyn StorageAPI>>, info: DiskInfo, incl_healing: bool) {
        // Check if one of the drives in the set is being healed.
        // this information is used by scanner to skip healing
        // this erasure set while it calculates the usage.
        if !info.error.is_empty() {
            return;
        }
        let (is_healing, is_scanning) = (info.healing, info.scanning);
        let entry = (disk.clone(), info);
        if is_healing {
            self.healing_count += 1;
            if incl_healing {
                self.healing.push(entry);
            }
        } else if is_scanning {
            self.scanning.push(entry);
        } else {
            self.idle.push(entry);
        }
    }

/// Prefers disks that are not being scanned, then adds the scanning and the healing ones.
    pub(super) fn into_ordered(self) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<DiskInfo>, i32) {
        let (disks, infos) = self.idle.into_iter().chain(self.scanning).chain(self.healing).unzip();
        (disks, infos, self.healing_count)
    }
}

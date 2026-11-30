use crate::BatchCounts;
use crate::batch_expire::expire_obj_info::ExpireObjInfo;
use crate::batch_expire::purged_counts::PurgedCounts;

impl BatchCounts {
// expireAllFailed counts the versions of info, as the walk saw them, that a
    // failed purge of all its versions did not remove: those beyond the objects
    // and markers it removed, at least one.
    pub fn expire_all_failed(&mut self, info: &ExpireObjInfo, purged: PurgedCounts) {
        let mut failed_objects = std::cmp::max(info.num_versions as i64 - info.delete_marker_count - purged.objects, 0);
        let failed_markers = std::cmp::max(info.delete_marker_count - purged.markers, 0);
        if failed_objects + failed_markers == 0 {
            failed_objects = 1;
        }
        self.objects_failed += failed_objects;
        self.delete_markers_failed += failed_markers;
    }

/// Counts one version that could not be expired.
    pub(super) fn version_failed(&mut self, delete_marker: bool) {
        if delete_marker {
            self.delete_markers_failed += 1;
        } else {
            self.objects_failed += 1;
        }
    }
}
#[cfg(test)]
#[path = "batch_counts_tests.rs"]
mod batch_counts_tests;

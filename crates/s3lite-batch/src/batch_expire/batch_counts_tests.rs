//! What a failed purge of a key counts against the job.
#![warn(unused_must_use)]
use super::*;
use crate::ObjectInfo;

fn seen(num_versions: i32, markers: i64) -> ExpireObjInfo {
    ExpireObjInfo { object_info: ObjectInfo { num_versions, ..Default::default() }, expire_all: true, delete_marker_count: markers }
}

#[test]
fn a_failed_purge_counts_the_versions_it_left_out() {
    let mut counts = BatchCounts::default();
    counts.expire_all_failed(&seen(5, 2), PurgedCounts { objects: 1, markers: 0 });
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (2, 2), "the versions the purge did not remove stay counted, objects and markers apart");
}

#[test]
fn a_purge_that_removed_everything_it_saw_still_counts_one_failure() {
    let mut counts = BatchCounts::default();
    counts.expire_all_failed(&seen(3, 1), PurgedCounts { objects: 2, markers: 1 });
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (1, 0), "the purge failed, so the key is never counted as clean");
}

#[test]
fn a_version_that_could_not_be_expired_is_counted_by_its_kind() {
    let mut counts = BatchCounts::default();
    counts.version_failed(false);
    counts.version_failed(true);
    counts.version_failed(true);
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (1, 2));
}
mod drive;

use super::{DrivePos, HealingTracker, LocalDrives, init_healing_tracker, load_healing_tracker, new_healing_tracker};
use crate::ports::storage::{StorageAPI, StoragePath};
use crate::cmd::healing_tracker::original_records_tests::OriginalRecords;
use drive::MemoryDrive;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_time::Timestamp;
use s3lite_types::cmd::BucketInfo;
use std::collections::HashMap;
use std::sync::Arc;

fn sys_dirs() -> SysDirs {
    SysDirs::new(".coverage.sys").unwrap()
}

#[tokio::test]
async fn a_legacy_checkpoint_recovers_the_current_disk_id_and_can_be_removed_from_the_drive() {
    let drive = Arc::new(MemoryDrive::new("/storage/replacement", 1, Some("replacement")));
    let checkpoint = HealingTracker { bucket: "photos".into(), items_healed: 2, ..Default::default() };
    *drive.checkpoint.lock() = Some(checkpoint.encode_msg(Vec::new()));
    let mut tracker = load_healing_tracker(&Ctx::background(), Some(drive.clone()), &sys_dirs(), &OriginalRecords).await.unwrap();
    assert_eq!(
        (tracker.id.as_str(), tracker.get_bucket().as_str(), tracker.items_healed),
        ("replacement", "photos", 2)
    );
    tracker.disk_index = -1;
    tracker.update_prepare();
    assert_eq!((tracker.pool_index, tracker.set_index, tracker.disk_index), (0, 0, 1));
    tracker.update_prepare();
    assert_eq!(tracker.sys_dirs(), &sys_dirs());
    tracker.delete(&Ctx::background()).await.unwrap();
    assert!(drive.checkpoint.lock().is_none());
}

#[test]
fn a_checkpoint_prepared_with_incomplete_identity_recovers_each_missing_disk_coordinate() {
    let disk = Arc::new(MemoryDrive::new("/storage/replacement", 1, Some("replacement")));
    let mut tracker = init_healing_tracker(disk, "active-heal", &sys_dirs());
    tracker.id.clear();
    tracker.update_prepare();
    assert_eq!(tracker.id, "replacement");
    tracker.pool_index = -1;
    tracker.update_prepare();
    assert_eq!(tracker.pool_index, 0);
    tracker.set_index = -1;
    tracker.update_prepare();
    assert_eq!(tracker.set_index, 0);
}

#[tokio::test]
async fn reloading_a_checkpoint_rejects_a_missing_drive_wrong_disk_and_corrupted_data() {
    let missing = load_failure(None).await;
    assert!(missing.contains("nil drive"));
    let unformatted = Arc::new(MemoryDrive::new("/storage/replacement", 0, None));
    assert_eq!(load_failure(Some(unformatted)).await, "drive format unavailable");
    let drive = Arc::new(MemoryDrive::new("/storage/replacement", 0, Some("replacement")));
    assert_eq!(load_failure(Some(drive.clone())).await, "checkpoint missing");
    *drive.checkpoint.lock() = Some(vec![0xc1]);
    assert!(load_failure(Some(drive.clone())).await.contains("map"));
    let mismatched = HealingTracker { id: "old-disk".into(), ..Default::default() };
    *drive.checkpoint.lock() = Some(mismatched.encode_msg(Vec::new()));
    assert!(load_failure(Some(drive.clone())).await.contains("drive id mismatch expected old-disk"));
    let current = init_healing_tracker(drive.clone(), "active-heal", &sys_dirs());
    *drive.checkpoint.lock() = Some(current.encode_msg(Vec::new()));
    let loaded = load_healing_tracker(&Ctx::background(), Some(drive), &sys_dirs(), &OriginalRecords).await.unwrap();
    assert_eq!((loaded.id.as_str(), loaded.heal_id.as_str()), ("replacement", "active-heal"));
}

async fn load_failure(disk: Option<Arc<dyn StorageAPI>>) -> String {
    load_healing_tracker(&Ctx::background(), disk, &sys_dirs(), &OriginalRecords).await.err().unwrap().to_string()
}

#[test]
fn tracker_progress_reports_the_active_object_and_preserves_the_bucket_checkpoint() {
    let mut tracker = new_healing_tracker();
    tracker.last_update = Timestamp::from_unix(1_700_000_000, 20).unwrap();
    tracker.set_bucket("data");
    tracker.set_object("prefix/latest");
    assert_eq!(tracker.get_bucket(), "data");
    assert_eq!(tracker.get_object(), "prefix/latest");
    assert_eq!(tracker.get_last_update(), tracker.last_update);
    let buckets = ["data", "other"].map(|name| BucketInfo { name: name.into(), ..Default::default() });
    tracker.set_queued_buckets(&buckets);
    tracker.update_progress(true, false, 4096);
    tracker.bucket_done("data");
    assert!(tracker.is_healed("data"));
    assert!(!tracker.is_healed("other"));
    assert_eq!(tracker.queued_buckets, ["other"]);
    tracker.set_queued_buckets(&buckets);
    assert_eq!(tracker.queued_buckets, ["other"]);
    tracker.update_progress(false, false, 1024);
    tracker.resume();
    let report = tracker.to_healing_disk();
    assert_eq!((report.items_healed, report.bytes_done, report.items_failed), (1, 4096, 0));
    let mut json = Vec::new();
    tracker.print_to(&mut json);
    let view: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(view["Object"], "prefix/latest");
}

#[test]
fn registering_a_drive_replaces_the_endpoint_and_set_slot_together() {
    let drives = LocalDrives::new();
    let endpoint = MemoryDrive::new("/storage/data", 1, Some("old")).endpoint();
    let first: Arc<dyn StorageAPI> = Arc::new(MemoryDrive::new("/storage/data", 1, Some("old")));
    let replacement: Arc<dyn StorageAPI> = Arc::new(MemoryDrive::new("/storage/data", 1, Some("new")));
    let pos = DrivePos { pool: 0, set: 0, drive: 1 };
    drives.replace_map(HashMap::from([(endpoint.string(), first.clone())]));
    assert!(drives.contains(&endpoint.string()));
    assert!(Arc::ptr_eq(&drives.via_endpoint(&endpoint).unwrap(), &first));
    drives.register(pos, &replacement, false);
    assert!(Arc::ptr_eq(&drives.get(&endpoint.string()).unwrap(), &replacement));

    drives.reset(&[(1, 2)]);
    assert!(drives.at(pos).is_none());
    assert!(!drives.contains(&endpoint.string()));
    drives.register_endpoint(&endpoint, &first);
    drives.register(pos, &replacement, true);
    assert!(Arc::ptr_eq(&drives.at(pos).unwrap(), &replacement));
    assert!(Arc::ptr_eq(&drives.via_endpoint(&endpoint).unwrap(), &replacement));
    let listed = drives.snapshot();
    assert_eq!(listed.len(), 1);
    assert!(Arc::ptr_eq(listed[0].as_ref().unwrap(), &replacement));
}

#[test]
fn out_of_range_slots_do_not_pollute_the_distributed_drive_matrix() {
    let drives = LocalDrives::new();
    drives.reset(&[(1, 2)]);
    let disk: Arc<dyn StorageAPI> = Arc::new(MemoryDrive::new("/storage/off-layout", -1, Some("off-layout")));
    drives.register_endpoint(&disk.endpoint(), &disk);
    assert!(drives.via_endpoint(&disk.endpoint()).is_none());
    for pos in [
        DrivePos { pool: 1, set: 0, drive: 0 },
        DrivePos { pool: 0, set: 1, drive: 0 },
        DrivePos { pool: 0, set: 0, drive: 2 },
    ] {
        assert!(drives.at(pos).is_none());
    }
    assert!(Arc::ptr_eq(&drives.get("/storage/off-layout").unwrap(), &disk));
    assert_eq!(disk.waiting_calls(), 0);
    assert_eq!(format!("{disk}"), "/storage/off-layout");
    assert!(disk.as_any_arc().is_none());
    let path = StoragePath::new("photos", "prefix/file");
    assert_eq!((path.volume.as_str(), path.path.as_str()), ("photos", "prefix/file"));
}

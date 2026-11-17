//! `healingTracker`: the heal progress of a replaced drive that `StorageAPI::Healing` hands out.
use crate::common::*;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::cmd::healing_tracker::{
    healingTracker, healingTrackerFilename, initHealingTracker, loadHealingTracker, newHealingTracker,
};
use s3lite_types::cmd::BucketInfo;
use std::sync::Arc;

const TRACKER_PATH: &str = "buckets/.healing.bin";
// The system directory the fixtures pin (the upstream name of the drive layout).
const SYS: &str = ".minio.sys";

fn sys() -> SysDirs {
    SysDirs::new(SYS).unwrap()
}

fn drive() -> Arc<FakeStorage> {
    Arc::new(FakeStorage::new("/mnt/drive1"))
}

fn buckets(names: &[&str]) -> Vec<BucketInfo> {
    names.iter().map(|n| BucketInfo { Name: n.to_string(), ..Default::default() }).collect()
}

#[test]
fn a_tracker_starts_from_the_identity_of_its_drive() {
    let d = drive();
    let h = initHealingTracker(d.clone(), "heal-7", &sys());
    assert_eq!(h.ID, "drive-1");
    assert_eq!(h.HealID, "heal-7");
    assert_eq!(h.Path, "/mnt/drive1");
    assert_eq!(h.Endpoint, "/mnt/drive1");
    assert_eq!((h.PoolIndex, h.SetIndex, h.DiskIndex), (0, 1, 2));
    assert!(!h.Started.is_zero());
    assert!(h.disk.is_some());
    assert_eq!(healingTrackerFilename, ".healing.bin");
    let blank = newHealingTracker();
    assert_eq!((blank.ItemsHealed, blank.ItemsFailed, blank.ItemsSkipped), (0, 0, 0));
    assert!(blank.disk.is_none());
}

#[test]
fn progress_counts_success_skips_and_failures_separately() {
    let mut h = newHealingTracker();
    h.updateProgress(true, false, 100);
    h.updateProgress(true, true, 5); // success wins over skipped
    h.updateProgress(false, true, 40);
    h.updateProgress(false, false, 7);
    assert_eq!((h.ItemsHealed, h.BytesDone), (2, 105));
    assert_eq!((h.ItemsSkipped, h.BytesSkipped), (1, 40));
    assert_eq!((h.ItemsFailed, h.BytesFailed), (1, 7));
    h.resetHealing();
    assert_eq!((h.ItemsHealed, h.BytesDone, h.ItemsSkipped, h.BytesSkipped, h.ItemsFailed, h.BytesFailed), (0, 0, 0, 0, 0, 0));
}

#[test]
fn finishing_a_bucket_checkpoints_the_numbers_and_resume_returns_to_them() {
    let mut h = newHealingTracker();
    h.setQueuedBuckets(&buckets(&["a", "b", "c"]));
    assert_eq!(h.QueuedBuckets, vec!["a", "b", "c"]);
    h.updateProgress(true, false, 10);
    h.bucketDone("a");
    assert_eq!(h.HealedBuckets, vec!["a"]);
    assert_eq!(h.QueuedBuckets, vec!["b", "c"], "a finished bucket leaves the queue");
    assert_eq!((h.ResumeItemsHealed, h.ResumeBytesDone), (1, 10));
    assert!(h.isHealed("a") && !h.isHealed("b"));

    // work on the next bucket, then lose it: resume goes back to the checkpoint
    h.updateProgress(true, false, 90);
    h.updateProgress(false, false, 3);
    assert_eq!((h.ItemsHealed, h.BytesDone, h.ItemsFailed), (2, 100, 1));
    h.resume();
    assert_eq!((h.ItemsHealed, h.BytesDone, h.ItemsFailed, h.BytesFailed), (1, 10, 0, 0));
}

#[test]
fn queued_buckets_exclude_the_healed_ones_and_keep_the_order() {
    let mut h = newHealingTracker();
    h.HealedBuckets = vec!["b".to_string()];
    h.setQueuedBuckets(&buckets(&["c", "b", "a"]));
    assert_eq!(h.QueuedBuckets, vec!["c", "a"]);
}

#[test]
fn bucket_and_object_cursor_accessors() {
    let mut h = newHealingTracker();
    h.setBucket("photos");
    h.setObject("a/b.jpg");
    assert_eq!((h.getBucket().as_str(), h.getObject().as_str()), ("photos", "a/b.jpg"));
    assert!(h.getLastUpdate().is_zero());
}

#[test]
fn update_prepare_fills_identity_and_location_only_when_missing() {
    let d = drive();
    let mut h = newHealingTracker();
    h.disk = Some(d.clone());
    h.PoolIndex = -1;
    h.SetIndex = -1;
    h.DiskIndex = -1;
    h.update_prepare();
    assert_eq!(h.ID, "drive-1");
    assert_eq!((h.PoolIndex, h.SetIndex, h.DiskIndex), (0, 1, 2));

    // already complete: the drive is not asked again, even if its id changed meanwhile
    d.SetDiskID("drive-9");
    h.update_prepare();
    assert_eq!(h.ID, "drive-1");
}

#[test]
fn the_healing_disk_view_mirrors_the_tracker() {
    let mut h = initHealingTracker(drive(), "heal-1", &sys());
    h.ObjectsTotalCount = 50;
    h.ObjectsTotalSize = 5000;
    h.updateProgress(true, false, 100);
    h.updateProgress(false, false, 8);
    h.updateProgress(false, true, 2);
    h.setBucket("photos");
    h.setObject("a.jpg");
    h.RetryAttempts = 3;
    h.Finished = true;
    h.setQueuedBuckets(&buckets(&["x"]));
    let v = h.toHealingDisk();
    assert_eq!((v.ID.as_str(), v.HealID.as_str(), v.Endpoint.as_str(), v.Path.as_str()), ("drive-1", "heal-1", "/mnt/drive1", "/mnt/drive1"));
    assert_eq!((v.PoolIndex, v.SetIndex, v.DiskIndex), (0, 1, 2));
    assert_eq!((v.ObjectsTotalCount, v.ObjectsTotalSize), (50, 5000));
    assert_eq!((v.ItemsHealed, v.ItemsFailed, v.ItemsSkipped), (1, 1, 1));
    assert_eq!((v.BytesDone, v.BytesFailed, v.BytesSkipped), (100, 8, 2));
    assert_eq!((v.ObjectsHealed, v.ObjectsFailed), (1, 1), "the deprecated aliases carry the same numbers");
    assert_eq!((v.Bucket.as_str(), v.Object.as_str(), v.RetryAttempts, v.Finished), ("photos", "a.jpg", 3, true));
    assert_eq!(v.QueuedBuckets, vec!["x"]);
}

#[test]
fn print_to_writes_the_tracker_as_indented_json() {
    let h = initHealingTracker(drive(), "heal-1", &sys());
    let mut out: Vec<u8> = Vec::new();
    h.printTo(&mut out);
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("{\n"), "pretty printed: {text}");
    assert!(text.contains("\"ID\": \"drive-1\""));
    assert!(text.contains("\"HealID\": \"heal-1\""));
    assert!(!text.contains("disk"), "the drive handle is not part of the document");
}

#[tokio::test]
async fn delete_removes_the_tracker_file_non_recursively() {
    let d = drive();
    let h = initHealingTracker(d.clone(), "heal-1", &sys());
    d.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), vec![1]);
    h.delete(&ctx()).await.unwrap();
    assert_eq!(*d.deletes.lock().unwrap(), vec![(SYS.to_string(), TRACKER_PATH.to_string(), false)]);
    assert!(d.file(SYS, TRACKER_PATH).is_none());
    // deleting a tracker that is gone is the drive's error
    assert!(h.delete(&ctx()).await.is_err());
}

fn saved(d: &Arc<FakeStorage>, h: &healingTracker) {
    let bytes = h.MarshalMsg(Vec::new()).unwrap();
    d.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), bytes);
}

#[tokio::test]
async fn load_returns_the_stored_tracker_bound_to_the_drive() {
    let d = drive();
    let mut stored = initHealingTracker(d.clone(), "heal-1", &sys());
    stored.updateProgress(true, false, 77);
    stored.setQueuedBuckets(&buckets(&["a", "b"]));
    saved(&d, &stored);

    let h = loadHealingTracker(&ctx(), Some(d.clone()), &sys()).await.unwrap();
    assert_eq!((h.ID.as_str(), h.HealID.as_str()), ("drive-1", "heal-1"));
    assert_eq!((h.ItemsHealed, h.BytesDone), (1, 77));
    assert_eq!(h.QueuedBuckets, vec!["a", "b"]);
    assert!(h.disk.is_some(), "the loaded tracker writes back to the drive it came from");
}

#[tokio::test]
async fn load_accepts_a_tracker_without_an_id_and_rejects_another_drives() {
    let d = drive();
    let mut stored = newHealingTracker();
    stored.HealID = "heal-2".to_string();
    saved(&d, &stored);
    let h = loadHealingTracker(&ctx(), Some(d.clone()), &sys()).await.unwrap();
    assert_eq!(h.ID, "drive-1", "an empty stored id is filled from the drive");

    stored.ID = "some-other-drive".to_string();
    saved(&d, &stored);
    let err = loadHealingTracker(&ctx(), Some(d.clone()), &sys()).await.err().unwrap();
    assert_eq!(err.to_string(), "loadHealingTracker: drive id mismatch expected some-other-drive, got drive-1");
}

#[tokio::test]
async fn load_reports_a_missing_drive_a_missing_file_and_a_corrupt_file() {
    let err = loadHealingTracker(&ctx(), None, &sys()).await.err().unwrap();
    assert_eq!(err.to_string(), "loadHealingTracker: nil drive given");

    let d = drive();
    assert!(loadHealingTracker(&ctx(), Some(d.clone()), &sys()).await.err().unwrap().to_string().contains("file not found"));

    d.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), vec![0xc1, 0x00, 0x01]);
    assert!(loadHealingTracker(&ctx(), Some(d.clone()), &sys()).await.is_err(), "garbage is an error, not a default tracker");
}

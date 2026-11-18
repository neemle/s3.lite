//! `healingTracker`: the heal progress of a replaced drive that `StorageAPI::Healing` hands out.
use crate::common::*;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::cmd::healing_tracker::{
    HealingTracker, HEALING_TRACKER_FILENAME, init_healing_tracker, load_healing_tracker, new_healing_tracker,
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
    names.iter().map(|n| BucketInfo { name: n.to_string(), ..Default::default() }).collect()
}

#[test]
fn a_tracker_starts_from_the_identity_of_its_drive() {
    let d = drive();
    let h = init_healing_tracker(d, "heal-7", &sys());
    assert_eq!(h.id, "drive-1");
    assert_eq!(h.heal_id, "heal-7");
    assert_eq!(h.path, "/mnt/drive1");
    assert_eq!(h.endpoint, "/mnt/drive1");
    assert_eq!((h.pool_index, h.set_index, h.disk_index), (0, 1, 2));
    assert!(!h.started.is_zero());
    assert!(h.disk.is_some());
    assert_eq!(HEALING_TRACKER_FILENAME, ".healing.bin");
    let blank = new_healing_tracker();
    assert_eq!((blank.items_healed, blank.items_failed, blank.items_skipped), (0, 0, 0));
    assert!(blank.disk.is_none());
}

#[test]
fn progress_counts_success_skips_and_failures_separately() {
    let mut h = new_healing_tracker();
    h.update_progress(true, false, 100);
    h.update_progress(true, true, 5); // success wins over skipped
    h.update_progress(false, true, 40);
    h.update_progress(false, false, 7);
    assert_eq!((h.items_healed, h.bytes_done), (2, 105));
    assert_eq!((h.items_skipped, h.bytes_skipped), (1, 40));
    assert_eq!((h.items_failed, h.bytes_failed), (1, 7));
    h.reset_healing();
    assert_eq!((h.items_healed, h.bytes_done, h.items_skipped, h.bytes_skipped, h.items_failed, h.bytes_failed), (0, 0, 0, 0, 0, 0));
}

#[test]
fn finishing_a_bucket_checkpoints_the_numbers_and_resume_returns_to_them() {
    let mut h = new_healing_tracker();
    h.set_queued_buckets(&buckets(&["a", "b", "c"]));
    assert_eq!(h.queued_buckets, vec!["a", "b", "c"]);
    h.update_progress(true, false, 10);
    h.bucket_done("a");
    assert_eq!(h.healed_buckets, vec!["a"]);
    assert_eq!(h.queued_buckets, vec!["b", "c"], "a finished bucket leaves the queue");
    assert_eq!((h.resume_items_healed, h.resume_bytes_done), (1, 10));
    assert!(h.is_healed("a") && !h.is_healed("b"));

    // work on the next bucket, then lose it: resume goes back to the checkpoint
    h.update_progress(true, false, 90);
    h.update_progress(false, false, 3);
    assert_eq!((h.items_healed, h.bytes_done, h.items_failed), (2, 100, 1));
    h.resume();
    assert_eq!((h.items_healed, h.bytes_done, h.items_failed, h.bytes_failed), (1, 10, 0, 0));
}

#[test]
fn queued_buckets_exclude_the_healed_ones_and_keep_the_order() {
    let mut h = new_healing_tracker();
    h.healed_buckets = vec!["b".to_string()];
    h.set_queued_buckets(&buckets(&["c", "b", "a"]));
    assert_eq!(h.queued_buckets, vec!["c", "a"]);
}

#[test]
fn bucket_and_object_cursor_accessors() {
    let mut h = new_healing_tracker();
    h.set_bucket("photos");
    h.set_object("a/b.jpg");
    assert_eq!((h.get_bucket().as_str(), h.get_object().as_str()), ("photos", "a/b.jpg"));
    assert!(h.get_last_update().is_zero());
}

#[test]
fn update_prepare_fills_identity_and_location_only_when_missing() {
    let d = drive();
    let mut h = new_healing_tracker();
    h.disk = Some(d.clone());
    h.pool_index = -1;
    h.set_index = -1;
    h.disk_index = -1;
    h.update_prepare();
    assert_eq!(h.id, "drive-1");
    assert_eq!((h.pool_index, h.set_index, h.disk_index), (0, 1, 2));

    // already complete: the drive is not asked again, even if its id changed meanwhile
    d.set_disk_id("drive-9");
    h.update_prepare();
    assert_eq!(h.id, "drive-1");
}

#[test]
fn the_healing_disk_view_mirrors_the_tracker() {
    let mut h = init_healing_tracker(drive(), "heal-1", &sys());
    h.objects_total_count = 50;
    h.objects_total_size = 5000;
    h.update_progress(true, false, 100);
    h.update_progress(false, false, 8);
    h.update_progress(false, true, 2);
    h.set_bucket("photos");
    h.set_object("a.jpg");
    h.retry_attempts = 3;
    h.finished = true;
    h.set_queued_buckets(&buckets(&["x"]));
    let v = h.to_healing_disk();
    assert_eq!((v.id.as_str(), v.heal_id.as_str(), v.endpoint.as_str(), v.path.as_str()), ("drive-1", "heal-1", "/mnt/drive1", "/mnt/drive1"));
    assert_eq!((v.pool_index, v.set_index, v.disk_index), (0, 1, 2));
    assert_eq!((v.objects_total_count, v.objects_total_size), (50, 5000));
    assert_eq!((v.items_healed, v.items_failed, v.items_skipped), (1, 1, 1));
    assert_eq!((v.bytes_done, v.bytes_failed, v.bytes_skipped), (100, 8, 2));
    assert_eq!((v.objects_healed, v.objects_failed), (1, 1), "the deprecated aliases carry the same numbers");
    assert_eq!((v.bucket.as_str(), v.object.as_str(), v.retry_attempts, v.finished), ("photos", "a.jpg", 3, true));
    assert_eq!(v.queued_buckets, vec!["x"]);
}

#[test]
fn print_to_writes_the_tracker_as_indented_json() {
    let h = init_healing_tracker(drive(), "heal-1", &sys());
    let mut out: Vec<u8> = Vec::new();
    h.print_to(&mut out);
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("{\n"), "pretty printed: {text}");
    assert!(text.contains("\"ID\": \"drive-1\""));
    assert!(text.contains("\"HealID\": \"heal-1\""));
    assert!(!text.contains("disk"), "the drive handle is not part of the document");
}

#[tokio::test]
async fn delete_removes_the_tracker_file_non_recursively() {
    let d = drive();
    let h = init_healing_tracker(d.clone(), "heal-1", &sys());
    d.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), vec![1]);
    h.delete(&ctx()).await.unwrap();
    assert_eq!(*d.deletes.lock().unwrap(), vec![(SYS.to_string(), TRACKER_PATH.to_string(), false)]);
    assert!(d.file(SYS, TRACKER_PATH).is_none());
    // deleting a tracker that is gone is the drive's error
    assert!(h.delete(&ctx()).await.is_err());
}

fn saved(d: &Arc<FakeStorage>, h: &HealingTracker) {
    let bytes = h.marshal_msg(Vec::new()).unwrap();
    d.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), bytes);
}

#[tokio::test]
async fn load_returns_the_stored_tracker_bound_to_the_drive() {
    let d = drive();
    let mut stored = init_healing_tracker(d.clone(), "heal-1", &sys());
    stored.update_progress(true, false, 77);
    stored.set_queued_buckets(&buckets(&["a", "b"]));
    saved(&d, &stored);

    let h = load_healing_tracker(&ctx(), Some(d.clone()), &sys()).await.unwrap();
    assert_eq!((h.id.as_str(), h.heal_id.as_str()), ("drive-1", "heal-1"));
    assert_eq!((h.items_healed, h.bytes_done), (1, 77));
    assert_eq!(h.queued_buckets, vec!["a", "b"]);
    assert!(h.disk.is_some(), "the loaded tracker writes back to the drive it came from");
}

#[tokio::test]
async fn load_accepts_a_tracker_without_an_id_and_rejects_another_drives() {
    let d = drive();
    let mut stored = new_healing_tracker();
    stored.heal_id = "heal-2".to_string();
    saved(&d, &stored);
    let h = load_healing_tracker(&ctx(), Some(d.clone()), &sys()).await.unwrap();
    assert_eq!(h.id, "drive-1", "an empty stored id is filled from the drive");

    stored.id = "some-other-drive".to_string();
    saved(&d, &stored);
    let error = load_healing_tracker(&ctx(), Some(d.clone()), &sys()).await.err().unwrap();
    assert_eq!(error.to_string(), "loadHealingTracker: drive id mismatch expected some-other-drive, got drive-1");
}

#[tokio::test]
async fn load_reports_a_missing_drive_a_missing_file_and_a_corrupt_file() {
    let error = load_healing_tracker(&ctx(), None, &sys()).await.err().unwrap();
    assert_eq!(error.to_string(), "loadHealingTracker: nil drive given");

    let d = drive();
    assert!(load_healing_tracker(&ctx(), Some(d.clone()), &sys()).await.err().unwrap().to_string().contains("file not found"));

    d.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), vec![0xc1, 0x00, 0x01]);
    assert!(load_healing_tracker(&ctx(), Some(d.clone()), &sys()).await.is_err(), "garbage is an error, not a default tracker");
}

#[test]
fn a_tracker_built_by_hand_without_a_drive_or_a_system_directory_panics_where_it_needs_them() {
    // the contract of the crate documentation: `init_healing_tracker` and `load_healing_tracker` set both
    let mut tracker = new_healing_tracker();
    let message = s3lite_testkit::catch_panic(|| tracker.update_prepare()).unwrap_err();
    assert_eq!(message, "healing tracker without a drive");
    let message = s3lite_testkit::catch_panic(|| tracker.sys_dirs().meta().to_string()).unwrap_err();
    assert_eq!(message, "healing tracker without a system directory");
    // a tracker that knows its place does not look at the drive
    let mut placed = new_healing_tracker();
    (placed.id, placed.pool_index, placed.set_index, placed.disk_index) = ("id".to_string(), 0, 1, 2);
    placed.update_prepare();
    assert_eq!(placed.id, "id");
}

#[tokio::test]
async fn deleting_a_tracker_without_a_drive_panics_with_the_contract_message() {
    use futures::FutureExt;
    let tracker = new_healing_tracker();
    let outcome = std::panic::AssertUnwindSafe(tracker.delete(&ctx())).catch_unwind().await;
    let payload = outcome.unwrap_err();
    assert_eq!(s3lite_testkit::panic_message(&*payload), "healing tracker without a drive");
}

#[test]
fn each_missing_part_of_the_identity_makes_update_prepare_ask_the_drive() {
    for broken in 0..3 {
        let mut tracker = init_healing_tracker(drive(), "heal-1", &sys());
        tracker.id = "kept".to_string();
        match broken {
            0 => tracker.pool_index = -1,
            1 => tracker.set_index = -1,
            _ => tracker.disk_index = -1,
        }
        tracker.update_prepare();
        assert_eq!(tracker.id, "drive-1", "case {broken}: the identity is read again");
        assert_eq!((tracker.pool_index, tracker.set_index, tracker.disk_index), (0, 1, 2), "case {broken}");
    }
}

#[tokio::test]
async fn a_drive_that_cannot_tell_its_id_cannot_load_a_tracker() {
    let d = drive();
    *d.id_error.lock().unwrap() = Some("drive is gone".to_string());
    let error = load_healing_tracker(&ctx(), Some(d as Arc<dyn StorageAPI>), &sys()).await.err().unwrap();
    assert!(error.to_string().contains("drive is gone"), "{error}");
}

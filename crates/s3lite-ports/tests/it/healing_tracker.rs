//! `healingTracker`: the heal progress of a replaced drive that `StorageAPI::Healing` hands out.
use crate::common::{FakeStorage, ctx};
use s3lite_ports::ports::object::ObjectLayer;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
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
    let fake_storage = drive();
    let healing_tracker = init_healing_tracker(fake_storage, "heal-7", &sys());
    assert_eq!(healing_tracker.id, "drive-1");
    assert_eq!(healing_tracker.heal_id, "heal-7");
    assert_eq!(healing_tracker.path, "/mnt/drive1");
    assert_eq!(healing_tracker.endpoint, "/mnt/drive1");
    assert_eq!((healing_tracker.pool_index, healing_tracker.set_index, healing_tracker.disk_index), (0, 1, 2));
    assert!(!healing_tracker.started.is_zero());
    assert!(healing_tracker.disk.is_some());
    assert_eq!(HEALING_TRACKER_FILENAME, ".healing.bin");
    let blank = new_healing_tracker();
    assert_eq!((blank.items_healed, blank.items_failed, blank.items_skipped), (0, 0, 0));
    assert!(blank.disk.is_none());
}

#[test]
fn progress_counts_success_skips_and_failures_separately() {
    let mut healing_tracker = new_healing_tracker();
    healing_tracker.update_progress(true, false, 100);
    healing_tracker.update_progress(true, true, 5); // success wins over skipped
    healing_tracker.update_progress(false, true, 40);
    healing_tracker.update_progress(false, false, 7);
    assert_eq!((healing_tracker.items_healed, healing_tracker.bytes_done), (2, 105));
    assert_eq!((healing_tracker.items_skipped, healing_tracker.bytes_skipped), (1, 40));
    assert_eq!((healing_tracker.items_failed, healing_tracker.bytes_failed), (1, 7));
    healing_tracker.reset_healing();
    assert_eq!((healing_tracker.items_healed, healing_tracker.bytes_done, healing_tracker.items_skipped, healing_tracker.bytes_skipped, healing_tracker.items_failed, healing_tracker.bytes_failed), (0, 0, 0, 0, 0, 0));
}

#[test]
fn finishing_a_bucket_checkpoints_the_numbers_and_resume_returns_to_them() {
    let mut healing_tracker = new_healing_tracker();
    healing_tracker.set_queued_buckets(&buckets(&["a", "b", "c"]));
    assert_eq!(healing_tracker.queued_buckets, vec!["a", "b", "c"]);
    healing_tracker.update_progress(true, false, 10);
    healing_tracker.bucket_done("a");
    assert_eq!(healing_tracker.healed_buckets, vec!["a"]);
    assert_eq!(healing_tracker.queued_buckets, vec!["b", "c"], "a finished bucket leaves the queue");
    assert_eq!((healing_tracker.resume_items_healed, healing_tracker.resume_bytes_done), (1, 10));
    assert!(healing_tracker.is_healed("a") && !healing_tracker.is_healed("b"));

    // work on the next bucket, then lose it: resume goes back to the checkpoint
    healing_tracker.update_progress(true, false, 90);
    healing_tracker.update_progress(false, false, 3);
    assert_eq!((healing_tracker.items_healed, healing_tracker.bytes_done, healing_tracker.items_failed), (2, 100, 1));
    healing_tracker.resume();
    assert_eq!((healing_tracker.items_healed, healing_tracker.bytes_done, healing_tracker.items_failed, healing_tracker.bytes_failed), (1, 10, 0, 0));
}

#[test]
fn queued_buckets_exclude_the_healed_ones_and_keep_the_order() {
    let mut healing_tracker = new_healing_tracker();
    healing_tracker.healed_buckets = vec!["b".to_string()];
    healing_tracker.set_queued_buckets(&buckets(&["c", "b", "a"]));
    assert_eq!(healing_tracker.queued_buckets, vec!["c", "a"]);
}

#[test]
fn bucket_and_object_cursor_accessors() {
    let mut healing_tracker = new_healing_tracker();
    healing_tracker.set_bucket("photos");
    healing_tracker.set_object("a/b.jpg");
    assert_eq!((healing_tracker.get_bucket().as_str(), healing_tracker.get_object().as_str()), ("photos", "a/b.jpg"));
    assert!(healing_tracker.get_last_update().is_zero());
}

#[test]
fn update_prepare_fills_identity_and_location_only_when_missing() {
    let fake_storage = drive();
    let mut healing_tracker = new_healing_tracker();
    healing_tracker.disk = Some(fake_storage.clone());
    healing_tracker.pool_index = -1;
    healing_tracker.set_index = -1;
    healing_tracker.disk_index = -1;
    healing_tracker.update_prepare();
    assert_eq!(healing_tracker.id, "drive-1");
    assert_eq!((healing_tracker.pool_index, healing_tracker.set_index, healing_tracker.disk_index), (0, 1, 2));

    // already complete: the drive is not asked again, even if its id changed meanwhile
    fake_storage.set_disk_id("drive-9");
    healing_tracker.update_prepare();
    assert_eq!(healing_tracker.id, "drive-1");
}

#[test]
fn the_healing_disk_view_mirrors_the_tracker() {
    let mut healing_tracker = init_healing_tracker(drive(), "heal-1", &sys());
    healing_tracker.objects_total_count = 50;
    healing_tracker.objects_total_size = 5000;
    healing_tracker.update_progress(true, false, 100);
    healing_tracker.update_progress(false, false, 8);
    healing_tracker.update_progress(false, true, 2);
    healing_tracker.set_bucket("photos");
    healing_tracker.set_object("a.jpg");
    healing_tracker.retry_attempts = 3;
    healing_tracker.finished = true;
    healing_tracker.set_queued_buckets(&buckets(&["x"]));
    let healing_disk = healing_tracker.to_healing_disk();
    assert_eq!((healing_disk.id.as_str(), healing_disk.heal_id.as_str(), healing_disk.endpoint.as_str(), healing_disk.path.as_str()), ("drive-1", "heal-1", "/mnt/drive1", "/mnt/drive1"));
    assert_eq!((healing_disk.pool_index, healing_disk.set_index, healing_disk.disk_index), (0, 1, 2));
    assert_eq!((healing_disk.objects_total_count, healing_disk.objects_total_size), (50, 5000));
    assert_eq!((healing_disk.items_healed, healing_disk.items_failed, healing_disk.items_skipped), (1, 1, 1));
    assert_eq!((healing_disk.bytes_done, healing_disk.bytes_failed, healing_disk.bytes_skipped), (100, 8, 2));
    assert_eq!((healing_disk.objects_healed, healing_disk.objects_failed), (1, 1), "the deprecated aliases carry the same numbers");
    assert_eq!((healing_disk.bucket.as_str(), healing_disk.object.as_str(), healing_disk.retry_attempts, healing_disk.finished), ("photos", "a.jpg", 3, true));
    assert_eq!(healing_disk.queued_buckets, vec!["x"]);
}

#[test]
fn print_to_writes_the_tracker_as_indented_json() {
    let healing_tracker = init_healing_tracker(drive(), "heal-1", &sys());
    let mut out: Vec<u8> = Vec::new();
    healing_tracker.print_to(&mut out);
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("{\n"), "pretty printed: {text}");
    assert!(text.contains("\"ID\": \"drive-1\""));
    assert!(text.contains("\"HealID\": \"heal-1\""));
    assert!(!text.contains("disk"), "the drive handle is not part of the document");
}

#[tokio::test]
async fn delete_removes_the_tracker_file_non_recursively() {
    let fake_storage = drive();
    let healing_tracker = init_healing_tracker(fake_storage.clone(), "heal-1", &sys());
    fake_storage.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), vec![1]);
    healing_tracker.delete(&ctx()).await.unwrap();
    assert_eq!(*fake_storage.deletes.lock().unwrap(), vec![(SYS.to_string(), TRACKER_PATH.to_string(), false)]);
    assert!(fake_storage.file(SYS, TRACKER_PATH).is_none());
    // deleting a tracker that is gone is the drive's error
    assert!(healing_tracker.delete(&ctx()).await.is_err());
}

fn saved(fake_storage: &Arc<FakeStorage>, healing_tracker: &HealingTracker) {
    let bytes = healing_tracker.marshal_msg(Vec::new()).unwrap();
    fake_storage.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), bytes);
}

#[tokio::test]
async fn load_returns_the_stored_tracker_bound_to_the_drive() {
    let fake_storage = drive();
    let mut stored = init_healing_tracker(fake_storage.clone(), "heal-1", &sys());
    stored.update_progress(true, false, 77);
    stored.set_queued_buckets(&buckets(&["a", "b"]));
    saved(&fake_storage, &stored);

    let healing_tracker = load_healing_tracker(&ctx(), Some(fake_storage.clone()), &sys()).await.unwrap();
    assert_eq!((healing_tracker.id.as_str(), healing_tracker.heal_id.as_str()), ("drive-1", "heal-1"));
    assert_eq!((healing_tracker.items_healed, healing_tracker.bytes_done), (1, 77));
    assert_eq!(healing_tracker.queued_buckets, vec!["a", "b"]);
    assert!(healing_tracker.disk.is_some(), "the loaded tracker writes back to the drive it came from");
}

#[tokio::test]
async fn load_accepts_a_tracker_without_an_id_and_rejects_another_drives() {
    let fake_storage = drive();
    let mut stored = new_healing_tracker();
    stored.heal_id = "heal-2".to_string();
    saved(&fake_storage, &stored);
    let healing_tracker = load_healing_tracker(&ctx(), Some(fake_storage.clone()), &sys()).await.unwrap();
    assert_eq!(healing_tracker.id, "drive-1", "an empty stored id is filled from the drive");

    stored.id = "some-other-drive".to_string();
    saved(&fake_storage, &stored);
    let error = load_healing_tracker(&ctx(), Some(fake_storage.clone()), &sys()).await.err().unwrap();
    assert_eq!(error.to_string(), "loadHealingTracker: drive id mismatch expected some-other-drive, got drive-1");
}

#[tokio::test]
async fn load_reports_a_missing_drive_a_missing_file_and_a_corrupt_file() {
    let error = load_healing_tracker(&ctx(), None, &sys()).await.err().unwrap();
    assert_eq!(error.to_string(), "loadHealingTracker: nil drive given");

    let fake_storage = drive();
    assert!(load_healing_tracker(&ctx(), Some(fake_storage.clone()), &sys()).await.err().unwrap().to_string().contains("file not found"));

    fake_storage.files.lock().unwrap().insert((SYS.to_string(), TRACKER_PATH.to_string()), vec![0xc1, 0x00, 0x01]);
    assert!(load_healing_tracker(&ctx(), Some(fake_storage.clone()), &sys()).await.is_err(), "garbage is an error, not a default tracker");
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
    let fake_storage = drive();
    *fake_storage.id_error.lock().unwrap() = Some("drive is gone".to_string());
    let error = load_healing_tracker(&ctx(), Some(fake_storage as Arc<dyn StorageAPI>), &sys()).await.err().unwrap();
    assert!(error.to_string().contains("drive is gone"), "{error}");
}

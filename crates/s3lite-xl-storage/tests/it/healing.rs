//! Healing helper of the drive: the tracker file below `.minio.sys/buckets` and what `Healing()` makes of it.
use crate::common::{Drive, open_drive};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};

fn tracker_path(drive: &Drive) -> std::path::PathBuf {
    drive.path(&format!(".minio.sys/buckets/{HEALING_TRACKER_FILENAME}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_was_never_replaced_is_not_healing() {
    let drive = open_drive("heal-none");
    assert!(drive.xl.healing().is_none());
    assert!(drive.disk.healing().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tracker_file_makes_the_drive_report_its_healing_state() {
    let drive = open_drive("heal-some");
    let mut healing_tracker = new_healing_tracker();
    healing_tracker.id = "disk-b".to_string();
    healing_tracker.pool_index = 1;
    healing_tracker.set_index = 2;
    healing_tracker.disk_index = 3;
    healing_tracker.path = "/data/disk-b".to_string();
    healing_tracker.heal_id = "heal-123".to_string();
    let bytes = healing_tracker.marshal_msg(Vec::new()).unwrap();
    std::fs::write(tracker_path(&drive), &bytes).unwrap();

    let got = drive.disk.healing().expect("tracker present");
    assert_eq!(got.id, "disk-b");
    assert_eq!((got.pool_index, got.set_index, got.disk_index), (1, 2, 3));
    assert_eq!(got.path, "/data/disk-b");
    assert_eq!(got.heal_id, "heal-123");

    std::fs::remove_file(tracker_path(&drive)).unwrap();
    assert!(
        drive.disk.healing().is_none(),
        "healing is over once the tracker is deleted"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_tracker_file_means_not_healing() {
    // A tracker that was truncated (crash while saving) must not start a phantom heal.
    let drive = open_drive("heal-empty");
    std::fs::write(tracker_path(&drive), b"").unwrap();
    assert!(drive.xl.healing().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrupt_tracker_file_does_not_panic_and_yields_a_blank_tracker() {
    // Pinned (Go parity): a tracker that does not decode is logged, and the drive still reports "healing" with the
    // blank tracker the decoder started from.
    let drive = open_drive("heal-corrupt");
    std::fs::write(tracker_path(&drive), b"\xde\xad\xbe\xef not msgpack").unwrap();
    let panic_result = s3lite_testkit::catch_panic(|| drive.xl.healing());
    let got = panic_result.expect("no panic").expect("a blank tracker, not None");
    assert_eq!(got.id, "");
}

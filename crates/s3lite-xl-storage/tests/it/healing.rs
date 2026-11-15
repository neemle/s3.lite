//! Healing helper of the drive: the tracker file below `.minio.sys/buckets` and what `Healing()` makes of it.
use crate::common::*;
use s3lite_ports::cmd::healing_tracker::{healingTrackerFilename, newHealingTracker};

fn tracker_path(d: &Drive) -> std::path::PathBuf {
    d.path(&format!(".minio.sys/buckets/{healingTrackerFilename}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_was_never_replaced_is_not_healing() {
    let d = open_drive("heal-none");
    assert!(d.xl.Healing().is_none());
    assert!(d.disk.Healing().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tracker_file_makes_the_drive_report_its_healing_state() {
    let d = open_drive("heal-some");
    let mut t = newHealingTracker();
    t.ID = "disk-b".to_string();
    t.PoolIndex = 1;
    t.SetIndex = 2;
    t.DiskIndex = 3;
    t.Path = "/data/disk-b".to_string();
    t.HealID = "heal-123".to_string();
    let bytes = t.MarshalMsg(Vec::new()).unwrap();
    std::fs::write(tracker_path(&d), &bytes).unwrap();

    let got = d.disk.Healing().expect("tracker present");
    assert_eq!(got.ID, "disk-b");
    assert_eq!((got.PoolIndex, got.SetIndex, got.DiskIndex), (1, 2, 3));
    assert_eq!(got.Path, "/data/disk-b");
    assert_eq!(got.HealID, "heal-123");

    std::fs::remove_file(tracker_path(&d)).unwrap();
    assert!(
        d.disk.Healing().is_none(),
        "healing is over once the tracker is deleted"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_tracker_file_means_not_healing() {
    // A tracker that was truncated (crash while saving) must not start a phantom heal.
    let d = open_drive("heal-empty");
    std::fs::write(tracker_path(&d), b"").unwrap();
    assert!(d.xl.Healing().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrupt_tracker_file_does_not_panic_and_yields_a_blank_tracker() {
    // Pinned (Go parity): a tracker that does not decode is logged, and the drive still reports "healing" with the
    // blank tracker the decoder started from.
    let d = open_drive("heal-corrupt");
    std::fs::write(tracker_path(&d), b"\xde\xad\xbe\xef not msgpack").unwrap();
    let r = s3lite_testkit::catch_panic(|| d.xl.Healing());
    let got = r.expect("no panic").expect("a blank tracker, not None");
    assert_eq!(got.ID, "");
}

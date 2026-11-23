//! Disk identity: `format.json` gives the drive its ID and its position; the wrapper refuses a drive whose ID changed.
use crate::common::{ctx, format_json, is_storage_err, open_drive, open_formatted};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::StorageError as SE;
use std::time::Duration;

const SETS: &[&[&str]] = &[&["disk-a", "disk-b"], &["disk-c", "disk-d"]];
const OFFLINE: &str = "ffffffff-ffff-ffff-ffff-ffffffffffff";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_formatted_drive_knows_its_id_and_position() {
    let formatted = open_formatted("fmt", &format_json("disk-b", SETS, "SIPMOD+PARITY"), 0, 0, 1).unwrap();
    assert_eq!(formatted.xl.get_disk_id().unwrap(), "disk-b");
    assert_eq!(formatted.disk.get_disk_loc(), (0, 0, 1));
    assert!(!formatted.xl.r_lock().format_legacy, "SIPMOD+PARITY is not a legacy layout");
    assert!(!formatted.disk.is_online(), "the wrapper has no disk ID yet: it is not online");
    formatted.disk.set_disk_id("disk-b");
    assert!(formatted.disk.is_online(), "the wrapper's ID matches the format on disk");
    formatted.disk.set_disk_id("disk-other");
    assert!(!formatted.disk.is_online(), "a wrapper that expects another ID is offline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_crcmod_distribution_marks_a_legacy_layout() {
    let formatted = open_formatted("legacy", &format_json("disk-a", SETS, "CRCMOD"), 0, 0, 0).unwrap();
    assert!(formatted.xl.r_lock().format_legacy);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_in_the_wrong_position_is_refused_at_open() {
    // disk-c sits at (set 1, drive 0) in the layout but the endpoint says (set 0, drive 1).
    let error = open_formatted("wrongpos", &format_json("disk-c", SETS, "SIPMOD+PARITY"), 0, 0, 1)
        .err()
        .expect("refused");
    assert!(is_storage_err(&error, &SE::InconsistentDisk), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_id_that_is_not_in_the_layout_is_refused_at_open() {
    let error = open_formatted("unknown", &format_json("disk-zzz", SETS, "SIPMOD+PARITY"), 0, 0, 0)
        .err()
        .expect("refused");
    assert!(error.to_string().contains("not found"), "{error:#}");
    let error = open_formatted("offline", &format_json(OFFLINE, SETS, "SIPMOD+PARITY"), 0, 0, 0)
        .err()
        .expect("refused");
    assert!(error.to_string().contains("offline"), "{error:#}");
    let error = open_formatted("empty", &format_json("", SETS, "SIPMOD+PARITY"), 0, 0, 0)
        .err()
        .expect("refused");
    assert!(is_storage_err(&error, &SE::DiskNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_garbage_format_file_is_refused_at_open() {
    let error = open_formatted("garbage", "{ this is not json", 0, 0, 0)
        .err()
        .expect("refused");
    assert!(is_storage_err(&error, &SE::CorruptedFormat), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unformatted_drive_reports_unformatted() {
    let drive = open_drive("unformatted");
    let error = drive.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::UnformattedDisk), "{error:#}");
    assert!(!drive.disk.is_online());
    // Without a remembered ID the wrapper lets calls through (the server may be about to write format.json).
    drive.api().make_vol(&ctx(), "bucket-a".into()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replaced_drive_takes_the_wrapper_offline() {
    let formatted = open_formatted("replaced", &format_json("disk-b", SETS, "SIPMOD+PARITY"), 0, 0, 1).unwrap();
    formatted.disk.set_disk_id("disk-b");
    formatted.api().make_vol(&ctx(), "bucket-a".into()).await.unwrap();

    // The drive is swapped for another one: same position, new ID, in a new format.json.
    let other: &[&[&str]] = &[&["disk-a", "disk-new"], &["disk-c", "disk-d"]];
    std::fs::write(
        formatted.path(".minio.sys/format.json"),
        format_json("disk-new", other, "SIPMOD+PARITY"),
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await; // the ID is cached for one second

    let error = formatted.api().stat_vol(&ctx(), "bucket-a".into()).await.unwrap_err();
    assert!(
        is_storage_err(&error, &SE::DiskNotFound),
        "calls are refused once the ID changed: {error:#}"
    );
    assert!(!formatted.disk.is_online());

    formatted.disk.set_disk_id("disk-new");
    formatted.api()
        .stat_vol(&ctx(), "bucket-a".into())
        .await
        .expect("the wrapper accepts the new ID once told");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_format_file_that_turns_corrupt_is_reported_by_the_next_check() {
    let formatted = open_formatted("turncorrupt", &format_json("disk-a", SETS, "SIPMOD+PARITY"), 0, 0, 0).unwrap();
    formatted.disk.set_disk_id("disk-a");
    std::fs::write(formatted.path(".minio.sys/format.json"), b"\x00\x01 not json").unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let error = formatted.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::CorruptedFormat), "{error:#}");
    assert!(!formatted.disk.is_online());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_format_file_reads_as_unformatted() {
    let formatted = open_formatted("removed", &format_json("disk-a", SETS, "SIPMOD+PARITY"), 0, 0, 0).unwrap();
    std::fs::remove_file(formatted.path(".minio.sys/format.json")).unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let error = formatted.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::UnformattedDisk), "{error:#}");
}

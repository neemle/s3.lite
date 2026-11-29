use crate::it_tests::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};
use s3lite_ports::ports::storage::{FileSource, StoragePath};
use s3lite_types::cmd::DiskInfoOptions;
use crate::cmd::{new_xl_storage, new_xl_storage_disk_id_check};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::it_tests::lifecycle::knobs::Knobs;

pub(super) fn fresh_dir(tag: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    std::env::temp_dir().join(format!("s3lite-xl-life-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)))
}

/// Opens a drive of `host` at `directory`; the guard removes the directory.
pub(super) fn open_with(host: Arc<Knobs>, directory: PathBuf, cleanup: bool) -> anyhow::Result<Drive> {
    let xl = new_xl_storage(endpoint(&directory, 0, 0, 0), cleanup, host, sys());
    match xl {
        Ok(xl) => {
            let disk = new_xl_storage_disk_id_check(xl.clone(), false);
            Ok(Drive { dir: directory, xl, disk })
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&directory);
            Err(error)
        }
    }
}

fn write_format(directory: &Path, id: &str) {
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    std::fs::write(directory.join(".minio.sys/format.json"), format_json(id, layout, "SIPMOD+PARITY")).unwrap();
}

// ---- the path of the drive ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_path_that_is_no_directory_or_no_path_at_all_is_no_drive() {
    let mut ep = endpoint(&fresh_dir("nopath"), 0, 0, 0);
    ep.url.path = String::new();
    let error = new_xl_storage(ep, false, Arc::new(Knobs::new()), sys()).err().unwrap();
    assert!(error.to_string().to_lowercase().contains("invalid"), "{error:#}");

    let file = fresh_dir("file");
    std::fs::write(&file, b"x").unwrap();
    let error = open_with(Arc::new(Knobs::new()), file.clone(), false).err().unwrap();
    assert!(is_storage_err(&error, &SE::DiskNotDir), "{error:#}");
    std::fs::remove_file(file).unwrap();

    let long = fresh_dir("long").join("n".repeat(300));
    let error = open_with(Arc::new(Knobs::new()), long, false).err().unwrap();
    assert!(error.to_string().contains("too long") || is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_directory_with_missing_parents_is_created() {
    let directory = fresh_dir("parents").join("a/b/c");
    let drive = open_with(Arc::new(Knobs::new()), directory.clone(), false).unwrap();
    assert!(directory.join(".minio.sys/tmp").is_dir());
    let _ = std::fs::remove_dir_all(directory.parent().unwrap().parent().unwrap().parent().unwrap());
    drop(drive);
}

// ---- the root disk ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_is_not_small_enough_for_the_root_disk_threshold_opens_and_one_below_it_is_refused() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.root_threshold = AtomicU64::new(1);
    let drive = open_with(Arc::new(knobs), fresh_dir("rootok"), false).unwrap();
    drop(drive);

    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.root_threshold = AtomicU64::new(u64::MAX);
    let error = open_with(Arc::new(knobs), fresh_dir("rootsmall"), false).err().unwrap();
    assert!(is_storage_err(&error, &SE::DriveIsRoot), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_threshold_the_device_of_the_drive_is_compared_with_the_one_of_the_root() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    // The temporary directory of the tests is a mount of its own, not the root disk.
    let drive = open_with(Arc::new(knobs), fresh_dir("device"), false).unwrap();
    assert!(drive.xl.fs_type.len() > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_turns_into_the_root_disk_reports_it_in_its_disk_info() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.root_threshold = AtomicU64::new(1);
    let knobs = Arc::new(knobs);
    let directory = fresh_dir("turnroot");
    write_format(&directory, "disk-a");
    let drive = open_with(knobs.clone(), directory, false).unwrap();
    drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap();
    knobs.root_threshold.store(u64::MAX, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1100)).await; // the DiskInfo is cached for a second
    let error = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::DriveIsRoot), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_single_drive_server_does_not_use_direct_io_and_does_not_check_for_the_root_disk() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.single_drive = true;
    knobs.root_threshold = AtomicU64::new(u64::MAX);
    let drive = open_with(Arc::new(knobs), fresh_dir("single"), false).unwrap();
    assert!(!drive.xl.o_direct);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parts_are_written_through_aligned_direct_io_when_the_server_enables_it() {
    let mut knobs = Knobs::new();
    knobs.direct = true;
    let drive = open_with(Arc::new(knobs), fresh_dir("direct"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    let data: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
    let mut reader = &data[..];
    drive
        .api()
        .create_file(&ctx(), String::new(), StoragePath::new(BUCKET, "o/part.1"), FileSource { size: data.len() as i64, reader: &mut reader })
        .await
        .unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/o/part.1")).unwrap(), data);
    let bigger_meta = vec![5u8; 20_000];
    drive.api().write_all(&ctx(), BUCKET.into(), "big".into(), bigger_meta.clone()).await.unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/big")).unwrap(), bigger_meta);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_syncs_the_filesystem_does_so_after_renames_and_counts_it() {
    let mut knobs = Knobs::new();
    knobs.sync = true;
    let knobs = Arc::new(knobs);
    let drive = open_with(knobs.clone(), fresh_dir("osync"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    rename_in(&drive, "stage-1", "obj", &object_version("obj", "", 1_700_000_000)).await.unwrap();
    let report = knobs.os.report();
    assert!(report.life_time_ops.unwrap().get("Sync").copied().unwrap_or(0) >= 1);
}

// ---- the format file at open ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_format_file_that_cannot_be_read_at_open_is_told_by_what_went_wrong() {
    let cases = [
        (libc::ENOENT, None),
        (libc::EACCES, Some(SE::DiskAccessDenied)),
        (libc::EIO, Some(SE::FaultyDisk)),
    ];
    for (errno, want) in cases {
        let knobs = Knobs::new();
        knobs.migrate_errno.store(errno, Ordering::SeqCst);
        let result = open_with(Arc::new(knobs), fresh_dir("migrate"), false);
        match want {
            None => assert!(result.is_ok(), "a missing format file is an unformatted drive"),
            Some(want) => assert!(is_storage_err(&result.err().unwrap(), &want), "errno {errno}"),
        }
    }
    let knobs = Knobs::new();
    knobs.migrate_errno.store(libc::ENOSPC, Ordering::SeqCst);
    let error = open_with(Arc::new(knobs), fresh_dir("migrate"), false).err().unwrap();
    assert!(error.to_string().to_lowercase().contains("space"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disk_in_the_expected_set_but_wrong_slot_is_inconsistent() {
    let layout: &[&[&str]] = &[&["disk-b", "disk-a"]];
    let format = format_json("disk-a", layout, "SIPMOD+PARITY");
    let error = open_formatted("wrong-slot", &format, 0, 0, 0).err().expect("disk-a is in slot 1, endpoint expects slot 0");
    assert!(is_storage_err(&error, &SE::InconsistentDisk), "{error:#}");
}

// ---- a drive that disappears or changes under the server ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_disk_info_of_a_drive_that_is_gone_is_disk_not_found() {
    let directory = fresh_dir("gone");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory, false).unwrap();
    std::fs::remove_dir_all(&drive.dir).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await; // the disk ID is cached for a second
    let error = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::DiskNotFound), "{error:#}");
    let error = drive.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::DiskNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_directory_replaced_by_a_file_is_a_corrupted_backend() {
    let directory = fresh_dir("replaced");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory.clone(), false).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
    std::fs::write(&directory, b"not a drive").unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let error = drive.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::CorruptedBackend), "{error:#}");
    std::fs::remove_file(&directory).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unchanged_format_file_keeps_the_cached_id_and_a_moved_drive_is_inconsistent() {
    let directory = fresh_dir("moved");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory.clone(), false).unwrap();
    assert_eq!(drive.xl.get_disk_id().unwrap(), "disk-a");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(drive.xl.get_disk_id().unwrap(), "disk-a", "the file did not change: the cached ID stands");

    // The same drive ID, now at the other place of the layout: this endpoint expects disk-a at position 0.
    let layout: &[&[&str]] = &[&["disk-b", "disk-a"]];
    std::fs::write(directory.join(".minio.sys/format.json"), format_json("disk-a", layout, "SIPMOD+PARITY")).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let error = drive.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::InconsistentDisk), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_with_an_unfinished_healing_tracker_reports_healing_in_its_disk_info() {
    let directory = fresh_dir("healinfo");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory, false).unwrap();
    let info = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap();
    assert!(!info.healing);
    assert_eq!(info.id, "disk-a");

    let mut tracker = new_healing_tracker();
    tracker.id = "disk-a".to_string();
    let path = drive.path(&format!(".minio.sys/buckets/{HEALING_TRACKER_FILENAME}"));
    std::fs::write(path, tracker.marshal_msg(Vec::new()).unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let info = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap();
    assert!(info.healing, "the tracker says the drive is being healed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disk_info_cache_that_outlives_its_drive_reports_an_error() {
    let drive = open_drive("cacheoutlive");
    let cache = drive.xl.disk_info_cache.clone();
    let xl = drive.xl.clone();
    drop(drive);
    drop(xl);
    let error = cache.get_with_ctx().unwrap_err();
    assert!(error.to_string().contains("dropped"), "{error:#}");
}

// ---- the trash ----

/// What is in the trash apart from the probe file of the O_DIRECT check made when the drive was opened.
pub(super) fn purgeable_entries(drive: &Drive) -> usize {
    std::fs::read_dir(drive.path(".minio.sys/tmp/.trash"))
        .unwrap()
        .filter(|entry| !entry.as_ref().unwrap().file_name().to_string_lossy().starts_with(".writable-check-"))
        .count()
}

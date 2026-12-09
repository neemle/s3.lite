use super::*;

#[tokio::test]
async fn a_drive_of_a_set_of_sd_cards_writes_big_files_without_direct_io_although_the_deployment_keeps_it_on() {
    let drive = drive_sd("sd-write");
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    assert!(drive.host.odirect_enabled(), "the deployment keeps direct I/O on");
    assert!(!drive.storage.o_direct, "a drive of a set of SD cards refuses direct I/O for itself");

    // The same payload size as the direct-I/O drive: above the small block, so it takes the large buffer of the pool,
    // but it is copied the ordinary way because the drive does not do aligned writes.
    let payload: Vec<u8> = (0..70_000_usize).map(|index| (index % 251) as u8).collect();
    disk.write_all(&ctx, "photos".to_string(), "big.bin".to_string(), payload.clone()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "big.bin".to_string()).await.unwrap(), payload, "an ordinary copy of a big payload lands every byte");
    assert_eq!(std::fs::metadata(drive.directory.join("photos/big.bin")).unwrap().len(), 70_000, "the file on disk has the size that was written");
}

#[tokio::test]
async fn a_part_that_is_a_directory_or_shorter_than_announced_is_reported_as_it_is() {
    let drive = drive("part-check", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), version.clone()).await.unwrap();
    let mut on_disk = version.clone();
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();
    on_disk.parts[0].size = 4096;

    // A part name that is a directory is no part at all: the shard of a part is a file.
    std::fs::create_dir_all(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1"))).unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // A shard that is shorter than the metadata announces is a corrupt part.
    std::fs::remove_dir(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1"))).unwrap();
    std::fs::write(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1")), vec![b'x'; 10]).unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_FILE_CORRUPT]);
}#[tokio::test]
async fn a_part_check_of_a_volume_that_is_gone_names_the_volume_and_not_the_file() {
    let drive = drive("parts-gone", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "gone".to_string()).await.unwrap();

    let version = inline_version("gone", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("gone", "obj"), version.clone()).await.unwrap();
    let mut on_disk = version;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();

    // The directory of the volume is taken away while the drive stays open: every part of the object is gone
    // with it, and the answer names the volume instead of reporting a missing file.
    std::fs::remove_dir_all(drive.directory.join("gone")).unwrap();
    assert_eq!(disk.check_parts(&ctx, "gone".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_VOLUME_NOT_FOUND]);

    // A volume the drive never held answers the same way.
    assert_eq!(disk.check_parts(&ctx, "never".to_string(), "obj".to_string(), on_disk).await.unwrap().results, vec![CHECK_PART_VOLUME_NOT_FOUND]);
}

#[tokio::test]
async fn a_part_check_below_the_system_directory_skips_the_access_check_of_the_volume() {
    let drive = drive("parts-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    // Nothing below the system directory is ever a missing volume: the drive never stats the directory of such a
    // volume, so a staged upload that is not there answers a missing part and nothing else.
    let staged = inline_version(".s3lite.sys", "multipart/upload/obj", V1, b"hello");
    let mut on_disk = staged;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();
    let checked = disk.check_parts(&ctx, ".s3lite.sys".to_string(), "multipart/upload/obj".to_string(), on_disk).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_FILE_NOT_FOUND]);
}

#[tokio::test]
async fn a_part_that_cannot_be_stat_ed_for_a_reason_other_than_missing_is_answered_as_it_is() {
    let drive = drive("part-stat", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), version.clone()).await.unwrap();
    let mut on_disk = version;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();

    // A parent that is a file cannot be walked into: the part is missing, the volume is not.
    std::fs::write(drive.directory.join(format!("photos/obj/{DATA_DIR}")), b"x").unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // A symbolic link that names itself is neither a missing file nor a wrong parent: the drive has no mapping
    // for the answer of the file system and reports the part as unknown.
    std::fs::remove_file(drive.directory.join(format!("photos/obj/{DATA_DIR}"))).unwrap();
    std::os::unix::fs::symlink(DATA_DIR, drive.directory.join(format!("photos/obj/{DATA_DIR}"))).unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk).await.unwrap().results, vec![CHECK_PART_UNKNOWN]);
}

#[tokio::test]
async fn a_part_check_refuses_a_volume_that_names_nothing_and_a_name_no_file_system_can_hold() {
    let drive = drive("parts-names", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    let mut on_disk = version;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();

    let error = disk.check_parts(&ctx, "".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume that names nothing names no directory: {error:#}");
    let error = disk.check_parts(&ctx, "photos".to_string(), "x".repeat(256), on_disk).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "a name longer than any file system is refused before a part is stat'ed: {error:#}");
}

#[tokio::test]
async fn a_delete_names_the_volume_that_is_gone_and_the_name_that_is_too_long() {
    let drive = drive("delete-names", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let error = disk.delete(&ctx, "".to_string(), "obj".to_string(), DeleteOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    disk.make_vol(&ctx, "gone".to_string()).await.unwrap();
    std::fs::remove_dir_all(drive.directory.join("gone")).unwrap();
    let error = disk.delete(&ctx, "gone".to_string(), "obj".to_string(), DeleteOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the access check of the volume answers before the path is joined: {error:#}");

    let error = disk.delete(&ctx, "photos".to_string(), "x".repeat(256), DeleteOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn a_bulk_delete_stops_at_the_first_path_it_cannot_move_to_the_trash() {
    let drive = drive("bulk-stop", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "m/one".to_string(), b"1".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "m/two".to_string(), b"2".to_vec()).await.unwrap();

    let error = disk.delete_bulk(&ctx, "".to_string(), vec!["m/one".to_string()]).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = disk.delete_bulk(&ctx, "photos".to_string(), vec!["x".repeat(256)]).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A path another node has already taken away is the answer of the bulk delete: the paths before it are
    // already in the trash and the ones after it are never touched.
    let paths = vec!["m/one".to_string(), "m/gone".to_string(), "m/two".to_string()];
    let error = disk.delete_bulk(&ctx, "photos".to_string(), paths).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error), Some(libc::ENOENT), "the rename into the trash keeps the answer of the file system: {error:#}");
    assert!(!drive.directory.join("photos/m/one").exists(), "the path before the failure was moved to the trash");
    assert!(drive.directory.join("photos/m/two").exists(), "the path after the failure stays where it is");
}

#[tokio::test]
async fn a_delete_never_leaves_the_volume_it_was_given() {
    let drive = drive("delete-escape", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "a/b/c.txt".to_string(), b"x".to_vec()).await.unwrap();
    std::fs::write(drive.directory.join("outside.txt"), b"keep").unwrap();

    // An object name that walks out of the volume is refused: the delete stops at the base of the volume and
    // nothing else below the drive root is touched.
    disk.delete(&ctx, "photos".to_string(), "../outside.txt".to_string(), DeleteOptions::default()).await.unwrap();
    assert_eq!(std::fs::read(drive.directory.join("outside.txt")).unwrap(), b"keep", "a name walking up deletes nothing outside the volume");
    assert!(drive.directory.join("photos/a/b/c.txt").exists(), "the object of the refused delete stays where it is");

    // The volume itself is the base of the delete: the empty name names the base, and the base is never removed.
    disk.delete(&ctx, "photos".to_string(), "".to_string(), DeleteOptions::default()).await.unwrap();
    assert!(drive.directory.join("photos").exists(), "a delete never removes the volume it was given");
}

// --- The disk ID gate: what a call must name, and what a drive that cannot say answers ---------------------------

#[tokio::test]
async fn a_call_that_names_the_id_of_the_drive_is_admitted_when_the_drive_reports_it() {
    let formatted = drive("check-id", true);
    let disk = formatted.disk.clone();

    // The ID format.json holds is exactly the ID a call may name; an empty name asks for no check at all.
    disk.check_id(DISK_ID).unwrap();
    disk.check_id("").unwrap();

    // A drive that reports no ID of its own answers that error, which is not a mismatch of IDs.
    let unformatted = drive("check-id-unformatted", false);
    let error = unformatted.disk.check_id(DISK_ID).unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
}

#[tokio::test]
async fn a_drive_that_stopped_reporting_an_id_is_stale_and_answers_the_error_of_reading_it() {
    let drive = drive("stale-id", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    // The format file of the drive is gone while an ID is remembered: the wrapper cannot compare anything, so the
    // error of reading format.json is the answer of the call rather than DiskNotFound.
    std::fs::remove_file(drive.directory.join(".s3lite.sys/format.json")).unwrap();
    {
        let mut state = drive.storage.lock_exclusive();
        state.format_last_check = s3lite_time::Timestamp::default();
    }
    let error = disk.check_disk_stale().unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
    assert!(!disk.is_online(), "a drive that reports nothing is not the drive that was remembered");
}

#[tokio::test]
async fn the_disk_info_of_a_drive_whose_directory_is_gone_is_the_error_of_the_drive() {
    let drive = drive("disk-info-gone", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    // The directory of the drive was taken away from under the server: DiskInfo answers the error of the drive and
    // leaves the caller's struct untouched instead of reporting zeroes for a disk that is not there.
    std::fs::remove_dir_all(&drive.directory).unwrap();
    let mut info = DiskInfo::default();
    let error = disk.disk_info_outcome(&Ctx::background(), DiskInfoOptions::default(), &mut info).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");
    assert_eq!(info.id, "", "a DiskInfo that failed sets nothing");
}

#[tokio::test]
async fn the_scanner_of_a_local_drive_throttles_as_the_host_of_the_drive_asked() {
    let drive = drive("scanner", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let (updates, mut received) = tokio::sync::mpsc::channel(1);
    let mut cache = s3lite_types::reloc::usage_cache::DataUsageCache::default();
    cache.info.name = "photos".to_string();

    let scanned = disk
        .ns_scanner(
            &Ctx::background(),
            cache,
            NSScannerOpts { updates: Some(updates), scan_mode: crate::admin_types::HEAL_NORMAL_SCAN, should_sleep: Box::new(|| false) },
        )
        .await
        .unwrap();

    assert_eq!(scanned.info.name, format!("photos:{}", crate::admin_types::HEAL_NORMAL_SCAN), "the scan ran on the drive whose ID is remembered");
    assert!(drive.host.hooks.scanner_slept.load(Ordering::SeqCst), "the scan is asked to throttle as the host of the drive answers, not as the caller of the scan asked");
    assert!(received.recv().await.is_none(), "the scan closed the channel it was handed for the entries it found");
}

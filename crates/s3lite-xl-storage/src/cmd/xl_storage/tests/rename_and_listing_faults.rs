use super::*;

#[tokio::test]
async fn a_rename_of_a_name_the_file_system_cannot_hold_moves_nothing() {
    let (storage, dir) = open_drive("rename-name-too-long", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/stage")).unwrap();
    std::fs::write(dir.child("photos/stage/part.1"), b"part").unwrap();
    std::fs::write(dir.child("photos/a.txt"), b"a").unwrap();

    let too_long = "q".repeat(256); // one byte past the longest name a Linux file system holds

    // The source of a part rename is checked before the destination is even looked at.
    let error = storage.rename_part(&ctx, &RenameMove { src: StoragePath::new("photos", &format!("stage/{too_long}")), dst: StoragePath::new("photos", "upload/part.1") }, b"meta".to_vec(), "").await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "a source name no file system can hold is refused: {error:#}");

    // The destination of a part rename, before the part is moved.
    let error = storage.rename_part(&ctx, &RenameMove { src: StoragePath::new("photos", "stage/part.1"), dst: StoragePath::new("photos", &too_long) }, b"meta".to_vec(), "").await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    assert!(std::fs::metadata(dir.child("photos/stage/part.1")).is_ok(), "the part is still where it was staged");

    // The directory a part rename would make below the volume for the caller (the skip_parent of an RPC).
    let error = storage.rename_part(&ctx, &RenameMove { src: StoragePath::new("photos", "stage/part.1"), dst: StoragePath::new("photos", "upload/part.1") }, b"meta".to_vec(), &too_long).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "the base directory of the destination is checked like the names: {error:#}");
    assert!(std::fs::metadata(dir.child("photos/stage/part.1")).is_ok(), "and nothing moved");

    // A file rename, on both sides of it.
    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", &too_long), dst: StoragePath::new("photos", "b.txt") }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "a.txt"), dst: StoragePath::new("photos", &too_long) }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    assert!(std::fs::metadata(dir.child("photos/a.txt")).is_ok(), "the file was not moved");
}

#[tokio::test]
async fn a_part_rename_of_a_part_that_is_not_on_the_drive_names_the_upload() {
    let (storage, dir) = open_drive("rename-part-absent", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/stage")).unwrap();

    // The part of an upload this drive never received: the rename says the upload id is unknown,
    // which is what the peer that asked for the rename has to hear.
    let error = storage.rename_part(&ctx, &RenameMove { src: StoragePath::new("photos", "stage/part.1"), dst: StoragePath::new("photos", "upload/part.1") }, b"meta".to_vec(), "").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::UploadIDNotFound), "{error:#}");
    assert!(std::fs::metadata(dir.child("photos/upload/part.1")).is_err(), "nothing was created below the destination");
}

#[tokio::test]
async fn the_destination_volume_of_a_rename_must_be_a_volume_of_the_drive() {
    let (storage, dir) = open_drive("rename-dst-volume", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::write(dir.child("photos/a.txt"), b"a").unwrap();

    // The source volume is there; the destination names no volume at all.
    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "a.txt"), dst: StoragePath::new("", "b.txt") }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    assert!(std::fs::metadata(dir.child("photos/a.txt")).is_ok(), "the file is still in its volume");

    // A destination volume of a legal name that this drive does not hold: its directory is missing.
    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "a.txt"), dst: StoragePath::new("movies", "b.txt") }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the drive names the volume that is gone: {error:#}");
    assert!(std::fs::metadata(dir.child("photos/a.txt")).is_ok(), "and the file did not move");
}

#[tokio::test]
async fn a_check_or_a_stat_of_a_volume_the_drive_does_not_hold_names_the_volume() {
    let (storage, _dir) = open_drive("volume-not-held", FORMAT);
    let ctx = Ctx::background();

    // The parts of an object with no volume name: the volume is resolved before the object is looked at.
    let error = storage.verify_file(&ctx, "", "obj", new_file_info("obj", 4, 2)).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume name of a legal name that this drive does not hold: the volume answers before any part does.
    let error = storage.verify_file(&ctx, "photos", "obj", new_file_info("obj", 4, 2)).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // The metadata of parts and the stat of a name resolve the volume the same way.
    let error = storage.read_parts(&ctx, "", vec!["obj/data/part.1.meta".to_string()]).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = storage.stat_info_file(&ctx, "", "obj", false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = storage.stat_info_file(&ctx, "photos", "obj", false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume the drive does not hold is not reported as a missing path: {error:#}");
}

#[tokio::test]
async fn a_stat_of_a_pattern_the_globber_cannot_parse_is_refused() {
    let (storage, dir) = open_drive("stat-pattern", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/a")).unwrap();

    // A bracket left open is a broken pattern: the drive says so instead of listing nothing.
    let error = storage.stat_info_file(&ctx, "photos", "[a", true).await.unwrap_err();
    assert!(error.to_string().contains("syntax error in pattern"), "{error:#}");

    // A name that is too long is refused before the file system is asked for it.
    let error = storage.stat_info_file(&ctx, "photos", &"z".repeat(256), false).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn a_legacy_drive_reads_the_xl_json_of_an_object_it_never_migrated() {
    let (storage, dir) = open_drive("read-raw-legacy", LEGACY_FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/old")).unwrap();
    std::fs::write(dir.child("photos/old/xl.json"), br#"{"version":"1.0.1"}"#).unwrap();

    let volume_dir = storage.get_vol_dir("photos").unwrap();
    let old_object = dir.child("photos/old");
    let object = VolumeFile { volume: "photos", volume_dir: &volume_dir, file_path: &old_object };

    // No xl.meta: a drive of the old format reads the xl.json of the object instead.
    let (buffer, _) = storage.read_raw(&ctx, &object, false).unwrap();
    assert_eq!(buffer, br#"{"version":"1.0.1"}"#, "the object of a legacy drive is read from xl.json");

    // An xl.json of zero bytes is no object: the drive reports a missing file rather than nothing.
    std::fs::write(dir.child("photos/old/xl.json"), b"").unwrap();
    let error = storage.read_raw(&ctx, &object, false).unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
}

#[tokio::test]
async fn a_raw_read_names_the_volume_and_the_name_it_cannot_read() {
    let (storage, dir) = open_drive("read-xl-names", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), b"bytes that are no xl metadata, handed back as they are").unwrap();

    let info = storage.read_xl(&ctx, "photos", "obj", false).await.unwrap();
    assert_eq!(info.buf.unwrap(), b"bytes that are no xl metadata, handed back as they are", "ReadXL is the raw read of xl.meta");

    // No volume name, a name no file system can hold, and an object that is simply not there.
    let error = storage.read_xl(&ctx, "", "obj", false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = storage.read_xl(&ctx, "photos", &"y".repeat(256), false).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    let error = storage.read_xl(&ctx, "photos", "absent", false).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
}

#[test]
fn a_drive_of_a_server_without_a_root_disk_threshold_is_judged_by_the_device_it_lives_on() {
    let dir = UnitDir::new("root-threshold-unset");
    let mut host = ConfigHost::new();
    host.cicd = false;
    host.root_disk_threshold = 0; // S3LITE_ROOTDISK_THRESHOLD_SIZE unset: no size decides the root disk

    // With no threshold the answer is the file system's own: the drive is a root drive exactly when
    // it lives on the same device as the root of the system.
    let (_, root_drive) = get_disk_info(&host, &dir.path()).unwrap();
    assert_eq!(root_drive, crate::internal::disk::is_root_disk(&dir.path(), "/").unwrap(), "the drive and / are on one device exactly when the drive is a root drive");
}

#[test]
fn a_drive_of_an_erasure_set_on_an_sd_card_is_never_the_root_disk() {
    let dir = UnitDir::new("sd-card-not-root");
    let mut host = ConfigHost::new();
    host.cicd = false; // a real server, not a CI run
    host.erasure_sd = true; // S3LITE_ERASURE_SET_SD: the sets of this server live on SD cards

    let (info, root_drive) = get_disk_info(&host, &dir.path()).unwrap();
    assert!(!root_drive, "an SD card is never treated as the root disk, whatever device it lives on");
    assert!(info.total > 0, "the size of the drive is still reported");

    // A drive path no file system can name is refused before the device is asked for anything.
    let error = get_disk_info(&host, &format!("/{}", "r".repeat(256))).unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[test]
fn the_volume_list_of_a_drive_refuses_a_path_no_file_system_can_hold() {
    let host = ConfigHost::new();
    let ctx = Ctx::background();

    let error = list_vols(&host, &ctx, &format!("/{}", "v".repeat(256))).unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A drive directory that is not there: the listing of it is a missing drive.
    let dir = UnitDir::new("list-vols-gone");
    let error = list_vols(&host, &ctx, &dir.child("absent")).unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");
}

#[tokio::test]
async fn a_volume_name_that_names_a_path_below_a_file_keeps_the_answer_of_the_file_system() {
    let (storage, dir) = open_drive("make-vol-under-file", FORMAT);
    let ctx = Ctx::background();
    std::fs::write(dir.child("blocker"), b"not a directory").unwrap();

    // The drive only checks that a volume name is long enough: a name that leads below a file of the
    // drive can be looked at no further than the file, and the answer of the file system is what the caller hears.
    let error = storage.make_vol(&ctx, "blocker/sub").await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "the drive does not dress the answer up: {error:#}");
    assert!(std::fs::read(dir.child("blocker")).unwrap() == b"not a directory", "the file is untouched and nothing was made below it");
}

#[test]
fn a_format_json_that_links_to_a_file_that_is_gone_is_an_unformatted_drive() {
    let dir = UnitDir::new("format-link-gone");
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::os::unix::fs::symlink(dir.child(".s3lite.sys/absent.json"), dir.child(".s3lite.sys/format.json")).unwrap();
    let storage = unopened_drive_at(&dir);

    // The format file is there to be looked at (a link), but what it points to is not: the drive reads
    // it as a drive with no format at all, not as a corrupted one.
    let error = storage.get_disk_id().unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
}

// ---------------------------------------------------------------------------------------------
// What a drive answers for a volume it is asked to stat, delete or list, and for a call whose
// context is already over.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_volume_that_is_not_there_and_a_volume_that_leads_below_a_file_are_answered_apart() {
    let (storage, dir) = open_drive("vol-stat-delete", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::write(dir.child("blocker"), b"not a directory").unwrap();

    // StatVol of a name that is no volume at all.
    let error = storage.stat_vol(&ctx, "").await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // StatVol of a name whose parents cannot be walked: the answer of the file system is kept.
    let error = storage.stat_vol(&ctx, "blocker/sub").await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "a volume below a file is not a missing volume: {error:#}");

    // DeleteVol of a name that is no volume, and of a name that leads below a file: the second is not
    // a missing volume and not a full one either.
    let error = storage.delete_vol(&ctx, "", false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = storage.delete_vol(&ctx, "blocker/sub", false).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "{error:#}");

    // A volume that holds something is refused as a bucket delete; an empty one goes away.
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    let error = storage.delete_vol(&ctx, "photos", false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotEmpty), "{error:#}");
    std::fs::remove_dir_all(dir.child("photos/obj")).unwrap();
    storage.delete_vol(&ctx, "photos", false).await.unwrap();
    assert!(!std::path::Path::new(&dir.child("photos")).exists(), "the empty volume is gone");
}

#[tokio::test]
async fn a_listing_of_a_call_that_is_already_over_answers_before_the_drive_looks() {
    let (storage, dir) = open_drive("list-dir-canceled", FORMAT);
    storage.make_vol(&Ctx::background(), "photos").await.unwrap();
    std::fs::write(dir.child("photos/x"), b"x").unwrap();

    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = storage.list_dir(&canceled, "", &StoragePath::new("photos", ""), -1).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled), "the drive does not read a directory for a call nobody waits for: {error:#}");

    // The volume of the listing itself is resolved after the original volume of the request.
    let ctx = Ctx::background();
    let error = storage.list_dir(&ctx, "", &StoragePath::new("", ""), -1).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // The original volume of a request may be the system bucket (never access-checked) or a name that
    // is no volume at all.
    storage.check_orig_volume_access(".s3lite.sys").unwrap();
    let error = storage.check_orig_volume_access(".").unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a dot names no volume: {error:#}");

    // A missing directory of the system bucket is a missing directory: the volume of a system call is
    // not asked for, so the answer is not turned into a volume error.
    let error = storage.list_dir(&ctx, "", &StoragePath::new(".s3lite.sys", "absent"), -1).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
}

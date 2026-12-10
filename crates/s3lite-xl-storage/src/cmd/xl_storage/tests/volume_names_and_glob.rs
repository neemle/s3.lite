use super::*;

#[tokio::test]
async fn a_volume_name_that_smuggles_a_traversal_names_no_directory() {
    let (storage, dir) = open_drive("vol-traversal", FORMAT);
    let ctx = Ctx::background();

    let error = storage.make_vol(&ctx, "a/../b").await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume name that leaves the drive names no directory: {error:#}");

    // A bulk make stops at the first volume it cannot make; a volume that is already there does not stop it.
    let error = storage.make_vol_bulk(&ctx, vec!["ab".to_string(), "photos".to_string()]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::typed_errors::RequestError::InvalidArgument), "{error:#}");
    assert!(!std::path::Path::new(&dir.child("photos")).exists(), "the volumes behind the refused one were not made");

    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.make_vol_bulk(&ctx, vec!["photos".to_string(), "movies".to_string()]).await.unwrap();
    assert!(std::path::Path::new(&dir.child("movies")).exists(), "a bulk make that only meets volumes that are already there succeeds");
}

// ---- what a drive does when a part, a file or a directory is renamed, and what it answers when it checks a part ----

#[tokio::test]
async fn a_part_renamed_to_a_directory_name_is_refused() {
    let (storage, dir) = open_drive("rename-part-slash", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/stage")).unwrap();
    std::fs::write(dir.child("photos/stage/part.1"), b"part").unwrap();

    // The source names a file; only the destination names a directory, and a part is never a directory.
    let mv = RenameMove { src: StoragePath::new("photos", "stage/part.1"), dst: StoragePath::new("photos", "upload/") };
    let error = storage.rename_part(&ctx, &mv, b"meta".to_vec(), "").await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
    assert!(std::fs::metadata(dir.child("photos/stage/part.1")).is_ok(), "nothing moved: the part is still where it was staged");
}

#[tokio::test]
async fn a_part_renamed_to_a_name_too_long_for_its_meta_file_reports_the_name() {
    let (storage, dir) = open_drive("rename-part-long", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/stage")).unwrap();
    std::fs::write(dir.child("photos/stage/part.1"), b"part").unwrap();

    // The part file itself still fits the file system; the name of its .meta is five bytes longer and does not.
    let long = "p".repeat(255);
    let mv = RenameMove { src: StoragePath::new("photos", "stage/part.1"), dst: StoragePath::new("photos", &long) };
    let error = storage.rename_part(&ctx, &mv, b"meta".to_vec(), "").await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "the metadata of the part can name no file: {error:#}");
    assert!(std::fs::metadata(dir.child(&format!("photos/{long}"))).is_ok(), "the part file itself was renamed");
    assert!(std::fs::metadata(dir.child("photos/stage/part.1")).is_err(), "and is no longer staged");
}

#[tokio::test]
async fn a_part_rename_of_a_volume_that_names_no_directory_moves_nothing() {
    let (storage, dir) = open_drive("rename-part-volume", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/stage")).unwrap();
    std::fs::write(dir.child("photos/stage/part.1"), b"part").unwrap();

    let mv = RenameMove { src: StoragePath::new("", "stage/part.1"), dst: StoragePath::new("photos", "upload/part.1") };
    let error = storage.rename_part(&ctx, &mv, b"meta".to_vec(), "").await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    assert!(std::fs::metadata(dir.child("photos/stage/part.1")).is_ok(), "the volumes of a rename are resolved before anything is touched");
}

#[tokio::test]
async fn a_directory_renamed_onto_an_empty_directory_takes_its_place() {
    let (storage, dir) = open_drive("rename-dir-empty", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/from/inner")).unwrap();
    std::fs::write(dir.child("photos/from/inner/x.txt"), b"x").unwrap();
    std::fs::create_dir_all(dir.child("photos/to")).unwrap();

    // An empty directory is an empty object directory: the rename is allowed to overwrite it.
    storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "from/"), dst: StoragePath::new("photos", "to/") }).await.unwrap();
    assert!(std::fs::metadata(dir.child("photos/to/inner/x.txt")).is_ok(), "the tree moved into the directory that was empty");
    assert!(std::fs::metadata(dir.child("photos/from")).is_err(), "the source directory is gone");
}

#[tokio::test]
async fn a_directory_renamed_onto_a_directory_that_holds_something_is_refused() {
    let (storage, dir) = open_drive("rename-dir-full", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/from")).unwrap();
    std::fs::create_dir_all(dir.child("photos/to")).unwrap();
    std::fs::write(dir.child("photos/to/keep.txt"), b"keep").unwrap();

    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "from/"), dst: StoragePath::new("photos", "to/") }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a destination that holds something is never cleared: {error:#}");
    assert!(std::fs::metadata(dir.child("photos/to/keep.txt")).is_ok(), "what the destination held is still there");
    assert!(std::fs::metadata(dir.child("photos/from")).is_ok(), "and the source was not moved");
}

#[tokio::test]
async fn a_directory_renamed_onto_a_file_is_refused() {
    let (storage, dir) = open_drive("rename-dir-file", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/from")).unwrap();
    std::fs::write(dir.child("photos/to"), b"not a directory").unwrap();

    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "from/"), dst: StoragePath::new("photos", "to/") }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a file is no empty object directory: {error:#}");
    assert_eq!(std::fs::read(dir.child("photos/to")).unwrap(), b"not a directory", "the file was not replaced");
}

#[tokio::test]
async fn a_directory_renamed_into_a_path_below_a_file_keeps_the_answer_of_the_file_system() {
    let (storage, dir) = open_drive("rename-dir-under-file", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/from")).unwrap();
    std::fs::write(dir.child("photos/blocker"), b"file").unwrap();

    // The destination cannot even be looked at: one of its parents is a file.
    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "from/"), dst: StoragePath::new("photos", "blocker/sub/") }).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "the drive does not dress the answer up: {error:#}");
}

#[tokio::test]
async fn a_file_renamed_onto_a_directory_is_answered_as_a_missing_file() {
    let (storage, dir) = open_drive("rename-file-onto-dir", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::write(dir.child("photos/from.txt"), b"x").unwrap();
    std::fs::create_dir_all(dir.child("photos/dest")).unwrap();

    // Neither name ends in a slash, so the rename is tried; the file system refuses to put a file over a directory.
    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "from.txt"), dst: StoragePath::new("photos", "dest") }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "a directory is no destination for a file: {error:#}");
    assert!(std::fs::metadata(dir.child("photos/from.txt")).is_ok(), "the file stayed where it was");
}

#[tokio::test]
async fn a_directory_renamed_into_itself_is_refused() {
    let (storage, dir) = open_drive("rename-dir-into-itself", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/a")).unwrap();

    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "a/"), dst: StoragePath::new("photos", "a/b/") }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "a directory cannot be moved below itself: {error:#}");
    assert!(std::fs::metadata(dir.child("photos/a")).is_ok(), "the directory is still there");
}

#[tokio::test]
async fn a_rename_of_a_volume_the_drive_does_not_hold_names_the_volume() {
    let (storage, _dir) = open_drive("rename-no-volume", FORMAT);
    let ctx = Ctx::background();

    // The drive holds no "photos" directory: the rename says which volume is gone before it looks at the paths.
    let error = storage.rename_file(&ctx, &RenameMove { src: StoragePath::new("photos", "from.txt"), dst: StoragePath::new("photos", "to.txt") }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
}

#[tokio::test]
async fn a_rename_inside_the_system_bucket_is_not_checked_like_a_bucket_of_objects() {
    let (storage, dir) = open_drive("rename-sys-bucket", FORMAT);
    let ctx = Ctx::background();
    std::fs::create_dir_all(dir.child(".s3lite.sys/tmp")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/tmp/x"), b"state").unwrap();

    storage.rename_file(&ctx, &RenameMove { src: StoragePath::new(".s3lite.sys", "tmp/x"), dst: StoragePath::new(".s3lite.sys", "tmp/y") }).await.unwrap();
    assert_eq!(std::fs::read(dir.child(".s3lite.sys/tmp/y")).unwrap(), b"state", "the state file of the drive moved");
}

#[tokio::test]
async fn the_drive_verifies_the_bitrot_of_a_part_file_it_has_on_disk() {
    let (storage, dir) = open_drive("bitrot-part", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj/data")).unwrap();
    std::fs::write(dir.child("photos/obj/data/part.1"), b"abcdefghij").unwrap();

    let mut hasher = s3lite_types::reloc::erasure::SHA256.new();
    hasher.write_from(b"abcdefghij").unwrap();
    let sum = hasher.sum(&[]);
    storage.bitrot_verify(&ctx, &dir.child("photos/obj/data/part.1"), BitrotSpec { part_size: 10, algo: s3lite_types::reloc::erasure::SHA256, sum: &sum, shard_size: 0 }).await.unwrap();

    // The file is the right length but its bytes hash elsewhere: the part on the drive is corrupt.
    let mut other = s3lite_types::reloc::erasure::SHA256.new();
    other.write_from(b"abcdefghxy").unwrap();
    let wrong = other.sum(&[]);
    let error = storage.bitrot_verify(&ctx, &dir.child("photos/obj/data/part.1"), BitrotSpec { part_size: 10, algo: s3lite_types::reloc::erasure::SHA256, sum: &wrong, shard_size: 0 }).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "{error:#}");

    // A part that is not on the drive cannot be verified at all.
    let error = storage.bitrot_verify(&ctx, &dir.child("photos/obj/data/part.2"), BitrotSpec { part_size: 10, algo: s3lite_types::reloc::erasure::SHA256, sum: &sum, shard_size: 0 }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
}

#[tokio::test]
async fn checking_a_part_answers_for_the_part_the_way_the_drive_sees_it() {
    let (storage, dir) = open_drive("verify-part", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj/data")).unwrap();
    std::fs::write(dir.child("photos/obj/data/part.1"), b"abcdefghij").unwrap();

    let mut hasher = s3lite_types::reloc::erasure::SHA256.new();
    hasher.write_from(b"abcdefghij").unwrap();
    let mut info = new_file_info("obj", 4, 2);
    info.erasure.checksums = vec![s3lite_types::cmd::ChecksumInfo { part_number: 1, algorithm: s3lite_types::reloc::erasure::SHA256, hash: hasher.sum(&[]) }];
    let part = ObjectPartInfo { number: 1, size: 10, actual_size: 10, mod_time: Default::default(), ..Default::default() };

    assert_eq!(storage.verify_part(&ctx, &dir.child("photos/obj/data/part.1"), &info, &part).await, s3lite_types::cmd::CHECK_PART_SUCCESS, "a part whose bytes hash to the sum the metadata carries is good");
    assert_eq!(storage.verify_part(&ctx, &dir.child("photos/obj/data/part.2"), &info, &part).await, s3lite_types::cmd::CHECK_PART_FILE_NOT_FOUND, "a part that is simply not on the drive is reported as missing");

    // A path that turns back on itself: the drive cannot open it, and that is neither a good part nor a missing one.
    std::os::unix::fs::symlink(dir.child("photos/obj/loop"), dir.child("photos/obj/loop")).unwrap();
    assert_eq!(storage.verify_part(&ctx, &dir.child("photos/obj/loop/part.1"), &info, &part).await, s3lite_types::cmd::CHECK_PART_UNKNOWN, "an unreadable path is an unknown answer, which is the answer a drive logs");
}

#[test]
fn the_part_of_a_volume_the_drive_cannot_find_is_answered_for_the_volume() {
    let (drive, dir) = open_drive("part-lstat", FORMAT);
    let looped = dir.child("loop");
    std::os::unix::fs::symlink(&looped, &looped).unwrap();

    let check = |volume_dir: &str, skip_access_check: bool| drive.check_part(&PartCheck { volume_dir, path: "obj", data_dir: "data", part_num: 1, expected_size: 10, skip_access_check });

    // The lstat of the part said "no such file", so the drive looks at the volume itself: it is not there.
    assert_eq!(check(&dir.child("gone"), false), s3lite_types::cmd::CHECK_PART_VOLUME_NOT_FOUND, "a volume the drive does not have is answered as a missing volume, not as a missing part");
    // The lstat answer is not "no such file", so the volume is never consulted.
    assert_eq!(check(&looped, false), s3lite_types::cmd::CHECK_PART_UNKNOWN, "a path that turns back on itself is neither a good part nor a missing one");
    // A drive configured to skip the access check trusts the lstat answer alone.
    assert_eq!(check(&dir.child("gone"), true), s3lite_types::cmd::CHECK_PART_FILE_NOT_FOUND, "without the access check a missing part stays a missing part");
}

#[tokio::test]
async fn the_metadata_of_a_part_that_cannot_be_read_says_why() {
    let (storage, dir) = open_drive("part-info", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    let volume_dir = storage.get_vol_dir("photos").unwrap();

    // A call that is already over answers before the drive looks at anything.
    let canceled = Ctx::background().child();
    canceled.cancel();
    let info = storage.read_part_info(&canceled, "photos", &volume_dir, "obj/data/part.1.meta").await;
    assert!(info.error.contains("canceled"), "the part names the reason its metadata was not read: {info:?}");
    assert_eq!(info.number, 1, "the part number still comes from the name of the metadata file");

    std::fs::create_dir_all(dir.child("photos/obj/data")).unwrap();
    std::fs::write(dir.child("photos/obj/data/part.2"), b"xy").unwrap();
    let info = storage.read_part_info(&ctx, "photos", &volume_dir, "obj/data/part.2.meta").await;
    assert!(!info.error.is_empty(), "a part that is there without its metadata file says why: {info:?}");

    std::fs::write(dir.child("photos/obj/data/part.3.meta"), b"not part metadata").unwrap();
    std::fs::write(dir.child("photos/obj/data/part.3"), b"xy").unwrap();
    let info = storage.read_part_info(&ctx, "photos", &volume_dir, "obj/data/part.3.meta").await;
    assert!(!info.error.is_empty(), "bytes that are no part metadata are reported instead of taken as an empty part: {info:?}");
}

#[tokio::test]
async fn a_globbed_stat_lists_what_the_pattern_matches_and_a_missing_name_is_reported() {
    let (storage, dir) = open_drive("stat-glob", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/a")).unwrap();
    std::fs::write(dir.child("photos/a/x.txt"), b"1234").unwrap();
    std::fs::write(dir.child("photos/b.txt"), b"12").unwrap();

    let stats = storage.stat_info_file(&ctx, "photos", "*", true).await.unwrap();
    let mut names: Vec<String> = stats.iter().map(|entry| entry.name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["a".to_string(), "b.txt".to_string()], "the pattern of the drive lists its entries, each named below the volume");
    let file = stats.iter().find(|entry| entry.name == "b.txt").unwrap();
    assert_eq!((file.size, file.dir), (2, false), "a listed file carries its size and is not a directory");
    assert!(stats.iter().any(|entry| entry.name == "a" && entry.dir), "a listed directory is named as one");

    // Without the pattern the drive stats one name; a name that is not there is a missing path, not a missing volume.
    let error = storage.stat_info_file(&ctx, "photos", "nope.txt", false).await.unwrap_err();
    assert!(is(&error, StorageError::PathNotFound), "{error:#}");
}

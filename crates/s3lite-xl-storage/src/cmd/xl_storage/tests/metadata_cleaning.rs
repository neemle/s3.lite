use super::*;

#[tokio::test]
async fn a_version_whose_part_size_is_negative_is_never_written_as_metadata() {
    let (drive, dir) = open_drive("meta-negative-part", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // The first metadata of the object: the version is refused before the drive builds any metadata.
    let mut fresh = inline_upload("photos", "obj", VERSION_A, b"hello");
    fresh.parts[0].size = -1;
    fresh.fresh = true;
    let error = drive.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, fresh).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "{error:#}");
    assert!(!holds(&dir, "photos/obj/xl.meta"), "metadata no shard size can be derived from never reaches the disk");

    // The same version added to the metadata of an object that is already there.
    let mut added = inline_upload("photos", "obj", VERSION_A, b"hello");
    added.parts[0].size = -1;
    let error = drive.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, added).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "{error:#}");
    assert!(!holds(&dir, "photos/obj/xl.meta"), "and the object of the version it would have replaced is not written either");
}

#[test]
fn moving_the_metadata_of_the_old_format_refuses_a_name_no_file_system_can_hold() {
    let (drive, dir) = open_drive("legacy-meta-long-name", LEGACY_FORMAT);
    let volume_dir = drive.get_vol_dir("photos").unwrap();

    let long = "e".repeat(256);
    let error = drive.rename_legacy_metadata(&volume_dir, &long).unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    assert!(!holds(&dir, &long), "the move of xl.json to xl.meta is refused before the file system is asked for it");
}

#[tokio::test]
async fn a_missing_metadata_file_names_the_volume_only_when_the_volume_itself_is_missing() {
    let (drive, dir) = open_drive("raw-meta-error", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    let volume_dir = drive.get_vol_dir("photos").unwrap();
    let object = VolumeFile { volume: "photos", volume_dir: &volume_dir, file_path: &dir.child("photos/obj/xl.meta") };

    // The volume of the drive is there, so only the file is missing.
    let error = drive.raw_metadata_err(&object, errno(libc::ENOENT));
    assert!(is(&error, StorageError::FileNotFound) && !is(&error, StorageError::VolumeNotFound), "the volume is stat'ed and found: {error:#}");

    // An error that is not "not there" keeps its own answer: the volume is never stat'ed for it.
    let error = drive.raw_metadata_err(&object, errno(libc::ELOOP));
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "{error:#}");

    // Nothing below the system directory is access-checked, so it is never a missing volume.
    let sys_dir = drive.get_vol_dir(".s3lite.sys").unwrap();
    let sys_file = VolumeFile { volume: ".s3lite.sys/config", volume_dir: &sys_dir, file_path: &dir.child(".s3lite.sys/config/usage.json") };
    let error = drive.raw_metadata_err(&sys_file, errno(libc::ENOENT));
    assert!(is(&error, StorageError::FileNotFound) && !is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume name that walks through a file is no missing volume: the file system says the directory cannot be
    // walked into, and the metadata error keeps its own answer.
    std::fs::write(dir.child("photos/obj"), b"not a directory").unwrap();
    let below = drive.get_vol_dir("photos/obj/sub").unwrap();
    let below_file = VolumeFile { volume: "photos/obj/sub", volume_dir: &below, file_path: &dir.child("photos/obj/sub/xl.meta") };
    let error = drive.raw_metadata_err(&below_file, errno(libc::ENOENT));
    assert!(is(&error, StorageError::FileNotFound) && !is(&error, StorageError::VolumeNotFound), "the volume is not missing, it cannot be walked into: {error:#}");
    // A volume the drive does not hold: the missing volume is named instead of the file.
    let absent = drive.get_vol_dir("absent").unwrap();
    let absent_file = VolumeFile { volume: "absent", volume_dir: &absent, file_path: &dir.child("absent/obj/xl.meta") };
    let error = drive.raw_metadata_err(&absent_file, errno(libc::ENOENT));
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
}

#[tokio::test]
async fn cleaning_an_object_that_names_no_volume_or_no_path_is_ignored() {
    let (drive, dir) = open_drive("clean-no-names", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "").await.unwrap();
    drive.clean_abandoned_data(&ctx, "", "obj").await.unwrap();
    assert!(!holds(&dir, "photos/obj"), "a name that is empty names no object, so the drive never looks one up");
}

#[tokio::test]
async fn cleaning_names_the_volume_it_does_not_hold_and_the_object_that_holds_no_metadata() {
    let (drive, dir) = open_drive("clean-missing-names", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let error = drive.clean_abandoned_data(&ctx, "..", "obj").await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume name that can name no directory is a missing volume, never a missing object: {error:#}");

    let error = drive.clean_abandoned_data(&ctx, "photos", "absent").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "an object with no xl.meta is a missing object: {error:#}");
    assert!(!holds(&dir, "photos/absent"), "nothing is made below the volume for an object that is not there");
}

#[tokio::test]
async fn cleaning_an_object_of_the_layout_before_the_indexed_one_leaves_it_exactly_as_it_is() {
    let (drive, dir) = open_drive("clean-other-format", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/old")).unwrap();
    std::fs::write(dir.child("photos/old/xl.meta"), LEGACY_JSON_XL_META).unwrap();
    std::fs::create_dir_all(dir.child(&format!("photos/old/{STRAY_DIR}"))).unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "old").await.unwrap();

    assert_eq!(std::fs::read(dir.child("photos/old/xl.meta")).unwrap(), LEGACY_JSON_XL_META, "metadata of another layout is not this format to rewrite");
    assert!(holds(&dir, &format!("photos/old/{STRAY_DIR}")), "the drive stops at the format of the metadata, before it ever lists the directory of the object");
}

#[tokio::test]
async fn cleaning_an_object_whose_metadata_cannot_be_decoded_reports_the_broken_metadata() {
    let (drive, dir) = open_drive("clean-rotten-meta", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/rotten")).unwrap();
    std::fs::write(dir.child("photos/rotten/xl.meta"), ROTTEN_XL_META).unwrap();

    let error = drive.clean_abandoned_data(&ctx, "photos", "rotten").await.unwrap_err();
    assert!(!is(&error, StorageError::FileNotFound), "an xl.meta of this format that no reader can parse is a broken object, not a missing one: {error:#}");
    assert_eq!(std::fs::read(dir.child("photos/rotten/xl.meta")).unwrap(), ROTTEN_XL_META, "nothing of a broken object is removed before its metadata could be read");
}

#[tokio::test]
async fn cleaning_an_object_whose_version_body_cannot_be_decoded_stops_before_it_touches_the_object() {
    let (drive, dir) = open_drive("clean-rotten-version", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // The file is of this format and the header of its version is intact; only the body of the version is not what
    // the header promises, which is what a half-written or rotted version of an object looks like on a drive.
    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.add_version(inline_upload("photos", "obj", VERSION_A, b"hello")).unwrap();
    xl.versions[0].meta = vec![0x90];
    let meta = xl.append_to(vec![]).unwrap();
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{STRAY_DIR}"))).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), &meta).unwrap();

    let error = drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap_err();

    assert!(!is(&error, StorageError::FileNotFound), "the metadata itself loads, only the body of its version cannot be read: {error:#}");
    assert!(holds(&dir, &format!("photos/obj/{STRAY_DIR}")), "the drive stops at the version it cannot read, before it removes a single directory of the object");
    assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), meta, "the metadata of an object whose version cannot be decoded is left for the operator to look at");
}

#[tokio::test]
async fn cleaning_an_object_removes_the_data_directory_no_version_of_it_refers_to() {
    let (drive, dir) = open_drive("clean-stray-dir", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let meta = meta_with_stale_inline(&drive, b"hello");
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{STRAY_DIR}"))).unwrap();
    std::fs::write(dir.child(&format!("photos/obj/{STRAY_DIR}/part.1")), b"orphan").unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), &meta).unwrap();
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{VERSION_A}"))).unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap();

    assert!(!holds(&dir, &format!("photos/obj/{STRAY_DIR}")), "the uuid directory that no version of the object references is gone");
    assert!(holds(&dir, &format!("photos/obj/{VERSION_A}")), "a directory named for a version the object does have is its data, and stays");
    assert!(holds(&dir, "photos/obj/xl.meta"), "the metadata of the object itself is never removed");
}

#[tokio::test]
async fn cleaning_an_object_drops_from_its_metadata_the_inline_entry_no_data_directory_of_it_holds() {
    let (drive, dir) = open_drive("clean-inline", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let meta = meta_with_stale_inline(&drive, b"hello");
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{VERSION_A}"))).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), &meta).unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap();

    let after = std::fs::read(dir.child("photos/obj/xl.meta")).unwrap();
    assert_ne!(after, meta, "the drive writes back the metadata it cleaned, not the bytes it read");

    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.load(&after).unwrap();
    let (keys, listed) = xl.data.list();
    listed.unwrap();
    assert!(!keys.iter().any(|key| key == STALE_INLINE_DIR), "the inline entry that names no data directory of the object is gone from its metadata: {keys:?}");
    assert_eq!(xl.data.find(VERSION_A), Some(&b"hello"[..]), "the inline data of the version the object does have is untouched");
}

#[tokio::test]
async fn cleaning_an_object_that_holds_nothing_stale_leaves_its_metadata_bytes_alone() {
    let (drive, dir) = open_drive("clean-inline-kept", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.add_version(inline_upload("photos", "obj", VERSION_A, b"hello")).unwrap();
    let meta = xl.append_to(vec![]).unwrap();
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{VERSION_A}"))).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), &meta).unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap();

    assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), meta, "an object with no stale data and no stale inline entry is not rewritten at all");
}

#[tokio::test]
async fn cleaning_an_object_whose_directory_holds_a_name_the_file_system_cannot_resolve_keeps_that_answer() {
    let (drive, dir) = open_drive("clean-listing-error", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let meta = meta_with_stale_inline(&drive, b"hello");
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), &meta).unwrap();
    std::os::unix::fs::symlink("x".repeat(4095), dir.child("photos/obj/too-long")).unwrap();

    let error = drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENAMETOOLONG), "a link whose target no file system can resolve ends the listing of the object directory: {error:#}");
    assert!(holds(&dir, "photos/obj/xl.meta"), "the cleaning stopped before it decided anything about the object, so its metadata is where it was");
}

// ---------------------------------------------------------------------------------------------
// The original volume a request names, and the inline-data state of a version the drive read.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_original_volume_a_request_names_must_be_a_volume_this_drive_holds() {
    let (drive, _dir) = open_drive("orig-volume-check", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    drive.check_orig_volume("").unwrap();
    drive.check_orig_volume("photos").unwrap();

    let error = drive.check_orig_volume("..").unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a name that can name no directory is no original volume: {error:#}");

    let error = drive.check_orig_volume("absent").unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume this drive does not hold is no original volume either: {error:#}");
}

#[test]
fn the_inline_data_state_of_a_version_is_settled_by_its_payload_its_size_and_the_version_it_carries() {
    let drive = unopened_drive();

    // No payload in the metadata and a size that is not zero: the caller still has to read the part of the object.
    let mut missing = new_file_info("obj", 4, 2);
    missing.size = 4;
    missing.version_id = VERSION_A.to_string();
    assert!(!drive.inline_data_settled(&mut missing, "/drive", "obj"), "a version whose payload is neither in its metadata nor marked inline is not settled");
    assert!(!missing.inline_data(), "and it gains no inline marker on the way out");

    // An object of no bytes: there is no part to read back, so its empty payload is the inline one.
    let mut empty = new_file_info("obj", 4, 2);
    assert!(drive.inline_data_settled(&mut empty, "/drive", "obj"), "a version of no bytes has nothing to read from the disk");
    assert!(empty.inline_data(), "and the drive marks its empty payload as the inline data of the metadata");

    // A version written with the inline header: it is final exactly as it came off the disk.
    let mut marked = new_file_info("obj", 4, 2);
    marked.size = 5;
    marked.data = Some(b"hello".to_vec());
    marked.set_inline_data();
    assert!(drive.inline_data_settled(&mut marked, "/drive", "obj"), "the header of the version already says its payload is inline, so the disk is never consulted");

    // A version of an object without versioning: it is the only version there, so no later write can conflict with it.
    let mut plain = new_file_info("obj", 4, 2);
    plain.size = 5;
    plain.data = Some(b"hello".to_vec());
    assert!(drive.inline_data_settled(&mut plain, "/drive", "obj"), "the current version of an object that has no version id cannot be shadowed by another one");
    assert!(plain.inline_data(), "and its payload is marked inline");

    // The same for the null version a suspended bucket keeps.
    let mut null = new_file_info("obj", 4, 2);
    null.size = 5;
    null.data = Some(b"hello".to_vec());
    null.version_id = NULL_VERSION_ID.to_string();
    assert!(drive.inline_data_settled(&mut null, "/drive", "obj"), "the null version of a suspended bucket is as unconflicted as the current one");
    assert!(null.inline_data(), "and its payload is marked inline as well");
}

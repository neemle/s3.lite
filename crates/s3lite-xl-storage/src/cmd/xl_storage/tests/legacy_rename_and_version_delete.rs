use super::*;

#[tokio::test]
async fn a_legacy_rename_of_a_destination_directory_it_cannot_list_keeps_the_answer_of_the_file_system() {
    let (drive, dir) = open_drive("legacy-list-fail", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    // An entry of the object directory whose target is longer than any path the file system can name: the
    // listing cannot tell what it is, and the drive must not read that as "there is no legacy data here".
    std::os::unix::fs::symlink("x".repeat(300), dir.child("photos/obj/too-long")).unwrap();

    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/eight", "obj"), inline_upload("photos", ".tmp/eight", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENAMETOOLONG), "the listing of the destination directory failed with its own answer: {error:#}");
    assert!(!holds(&dir, "photos/obj/xl.meta"), "a rename that could not look at the destination writes nothing");
}

#[tokio::test]
async fn a_legacy_rename_that_moved_a_directory_named_xl_json_into_place_cannot_read_it_back() {
    let (drive, dir) = open_drive("legacy-json-dir", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    // The drive moves xl.json to xl.meta without asking what it is: a directory of that name lands in the
    // metadata name and then cannot be read as metadata.
    std::fs::create_dir_all(dir.child("photos/obj/xl.json")).unwrap();

    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/nine", "obj"), inline_upload("photos", ".tmp/nine", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "the metadata the drive has just moved is not something it can read: {error:#}");
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_dir(), "the directory really was moved into the metadata name");
}

#[tokio::test]
async fn a_rename_that_would_write_a_version_with_a_negative_part_size_is_refused_before_anything_is_committed() {
    let (drive, dir) = open_drive("rename-negative-part", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let mut staged = inline_upload("photos", ".tmp/ten", VERSION_A, b"hello");
    staged.parts[0].size = -1;
    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/ten", "obj"), staged, s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "no shard size can be derived from a negative part size, so the version never reaches the drive: {error:#}");
    assert!(!holds(&dir, "photos/obj"), "nothing of the refused version is written");
}

#[tokio::test]
async fn a_drive_of_a_server_that_syncs_the_file_system_syncs_after_a_rename_it_could_not_finish() {
    let mut host = ConfigHost::new();
    host.fs_sync = true; // globalFSOSync: this server syncs the file system around a rename
    let (drive, _dir) = open_drive_with("rename-global-sync", FORMAT, host);
    let ctx = Ctx::background();

    let error = drive
        .rename_data(&ctx, &rename_within("absent", ".tmp/eleven", "obj"), inline_upload("absent", ".tmp/eleven", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the body of the rename was refused before it resolved a single path: {error:#}");

    let counted = drive.host.os_metrics().report().life_time_ops.expect("a drive that syncs counts the sync like any other call");
    assert_eq!(counted.get("Sync").copied(), Some(1), "the sync of rename_data runs whatever the answer of its body was");
}

#[test]
fn the_metadata_moved_out_of_the_old_format_is_synced_to_the_drive_only_when_the_move_worked() {
    let mut host = ConfigHost::new();
    host.fs_sync = true;
    let (drive, dir) = open_drive_with("legacy-meta-sync", LEGACY_FORMAT, host);
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.json"), br#"{"version":"1.0.1"}"#).unwrap();

    drive.rename_legacy_metadata(&drive.get_vol_dir("photos").unwrap(), "obj").unwrap();
    assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), br#"{"version":"1.0.1"}"#, "xl.json became xl.meta");
    let counted = drive.host.os_metrics().report().life_time_ops.expect("a sync is an OS call like any other");
    assert_eq!(counted.get("Sync").copied(), Some(1), "the sync follows a move that succeeded");
}

#[tokio::test]
async fn the_parts_of_a_destination_of_the_old_format_are_moved_aside_before_the_new_version_lands() {
    let (drive, dir) = open_drive("legacy-move-done", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    // An object of the old layout: its part files sit in the object directory, and the legacy data directory
    // that is to receive them is already there.
    std::fs::create_dir_all(dir.child("photos/obj/legacy")).unwrap();
    std::fs::write(dir.child("photos/obj/part.1"), b"first").unwrap();
    std::fs::write(dir.child("photos/obj/part.2"), b"second").unwrap();

    drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/fourteen", "obj"), inline_upload("photos", ".tmp/fourteen", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap();

    assert_eq!(std::fs::read(dir.child("photos/obj/legacy/part.1")).unwrap(), b"first", "the part of the old version moved into the legacy data directory");
    assert_eq!(std::fs::read(dir.child("photos/obj/legacy/part.2")).unwrap(), b"second", "and so did the next part of it");
    assert!(!holds(&dir, "photos/obj/part.1"), "the object directory does not hold the old payload any more");
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "the new version was committed over the object of the old format");
}

#[tokio::test]
async fn a_destination_of_the_old_format_that_holds_no_part_needs_no_legacy_data_directory() {
    let (drive, dir) = open_drive("legacy-absent", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/note.txt"), b"not a part of the old format").unwrap();

    drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/fifteen", "obj"), inline_upload("photos", ".tmp/fifteen", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap();

    assert!(!holds(&dir, "photos/obj/legacy"), "a destination with no part.N of the old format has no legacy data to preserve, so none is made");
    assert!(holds(&dir, "photos/obj/note.txt"), "the file that is not a part of the old format is left where it is");
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "the new version landed in the object directory");
}

#[tokio::test]
async fn a_version_delete_names_the_volume_and_refuses_a_name_no_file_system_can_hold() {
    let (drive, dir) = open_drive("delete-version-guards", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let error = drive.delete_version(&ctx, delete_req("", "obj", new_file_info("obj", 4, 2))).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume that can name no directory is a missing volume, never a missing object: {error:#}");

    let long = "d".repeat(256);
    let error = drive.delete_version(&ctx, delete_req("photos", &long, new_file_info(&long, 4, 2))).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    assert!(!holds(&dir, &long), "the drive refused the name before it read or wrote anything below it");
}

#[tokio::test]
async fn a_version_delete_on_a_drive_of_the_old_format_falls_back_to_the_xl_json_of_the_object() {
    let (drive, dir) = open_drive("delete-version-legacy", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // The object holds an xl.json of zero bytes: no version of it is there, and the current version is missing.
    std::fs::create_dir_all(dir.child("photos/empty")).unwrap();
    std::fs::write(dir.child("photos/empty/xl.json"), b"").unwrap();
    let error = drive.delete_version(&ctx, delete_req("photos", "empty", new_file_info("empty", 4, 2))).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "an empty xl.json is no object at all: {error:#}");

    // The same object asked for by a version id: an object of the old layout has no version of that id.
    let mut named = new_file_info("empty", 4, 2);
    named.version_id = VERSION_A.to_string();
    let error = drive.delete_version(&ctx, delete_req("photos", "empty", named)).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "a version id of an object that has none is a missing version: {error:#}");

    // No xl.json at all: the answer of the file system for the current version ...
    let error = drive.delete_version(&ctx, delete_req("photos", "gone", new_file_info("gone", 4, 2))).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // ... and a missing version for a version id, because no xl.json is ever found to convert.
    let mut named = new_file_info("gone", 4, 2);
    named.version_id = VERSION_A.to_string();
    let error = drive.delete_version(&ctx, delete_req("photos", "gone", named)).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");

    // An xl.json the file system cannot read at all keeps its own answer: the delete does not turn it into a
    // missing object, whatever the version id says.
    std::fs::create_dir_all(dir.child("photos/loop")).unwrap();
    std::os::unix::fs::symlink("xl.json", dir.child("photos/loop/xl.json")).unwrap();
    let error = drive.delete_version(&ctx, delete_req("photos", "loop", new_file_info("loop", 4, 2))).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "a link that leads to itself is answered by the file system: {error:#}");
}

#[tokio::test]
async fn a_version_delete_of_an_object_whose_metadata_cannot_be_read_says_why_and_removes_nothing() {
    let (drive, dir) = open_drive("delete-version-rotten", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/rotten")).unwrap();
    std::fs::write(dir.child("photos/rotten/xl.meta"), ROTTEN_XL_META).unwrap();

    let error = drive.delete_version(&ctx, delete_req("photos", "rotten", new_file_info("rotten", 4, 2))).await.unwrap_err();
    assert!(!is(&error, StorageError::FileNotFound) && !is(&error, StorageError::FileVersionNotFound), "an xl.meta of this format whose content cannot be read is a broken object, not a missing one: {error:#}");
    assert!(holds(&dir, "photos/rotten/xl.meta"), "nothing of a broken object is removed before its metadata could be read");

    // Content that is neither of this format nor the xl.json of an older drive is refused before anything is removed.
    std::fs::create_dir_all(dir.child("photos/plain")).unwrap();
    std::fs::write(dir.child("photos/plain/xl.meta"), b"just some text").unwrap();
    drive.delete_version(&ctx, delete_req("photos", "plain", new_file_info("plain", 4, 2))).await.unwrap_err();
    assert!(holds(&dir, "photos/plain/xl.meta"), "content that cannot be read is left where it is");
}

#[tokio::test]
async fn a_version_delete_of_a_version_the_object_does_not_have_names_the_version() {
    let (drive, dir) = open_drive("delete-version-absent", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    drive.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, inline_upload("photos", "obj", VERSION_A, b"hello")).await.unwrap();

    let mut other = new_file_info("obj", 5, 2);
    other.version_id = VERSION_B.to_string();
    let error = drive.delete_version(&ctx, delete_req("photos", "obj", other)).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "the object has the version it has, and no other: {error:#}");
    assert!(holds(&dir, "photos/obj/xl.meta"), "a version that is not there is not deleted, and the object keeps it");
}

#[tokio::test]
async fn a_version_delete_of_an_object_of_the_layout_before_the_indexed_one_removes_it_without_any_trashing() {
    let (drive, dir) = open_drive("delete-version-legacy-json", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/old")).unwrap();
    std::fs::write(dir.child("photos/old/xl.meta"), LEGACY_JSON_XL_META).unwrap();
    std::fs::write(dir.child("photos/old/part.1"), b"data!").unwrap();

    drive.delete_version(&ctx, delete_req("photos", "old", new_file_info("old", 4, 2))).await.unwrap();

    assert!(!holds(&dir, "photos/old/xl.meta"), "the version that was removed was the last one, so the metadata is gone");
    assert!(holds(&dir, "photos/old/part.1"), "a version of that layout names no data directory, so nothing at all was moved to the trash");
}

#[tokio::test]
async fn updating_the_metadata_names_the_volume_the_name_and_the_metadata_it_cannot_use() {
    let (drive, dir) = open_drive("update-metadata-guards", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let error = drive
        .update_metadata(&ctx, VolumePath { volume: "", path: "obj" }, with_user_metadata("obj"), s3lite_types::cmd::UpdateMetadataOpts::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume that can name no directory is a missing volume: {error:#}");

    let long = "u".repeat(256);
    let error = drive
        .update_metadata(&ctx, VolumePath { volume: "photos", path: &long }, with_user_metadata(&long), s3lite_types::cmd::UpdateMetadataOpts::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A name the file system cannot walk into is answered by the file system: the update does not mistake it for a
    // missing version of the object.
    std::fs::create_dir_all(dir.child("photos/loop")).unwrap();
    std::os::unix::fs::symlink("xl.meta", dir.child("photos/loop/xl.meta")).unwrap();
    let error = drive
        .update_metadata(&ctx, VolumePath { volume: "photos", path: "loop" }, with_user_metadata("loop"), s3lite_types::cmd::UpdateMetadataOpts::default())
        .await
        .unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "a link that leads to itself keeps the answer of the file system: {error:#}");

    // An xl.meta of this format whose content cannot be read is a broken object, not a missing version.
    std::fs::create_dir_all(dir.child("photos/rotten")).unwrap();
    std::fs::write(dir.child("photos/rotten/xl.meta"), ROTTEN_XL_META).unwrap();
    let error = drive
        .update_metadata(&ctx, VolumePath { volume: "photos", path: "rotten" }, with_user_metadata("rotten"), s3lite_types::cmd::UpdateMetadataOpts::default())
        .await
        .unwrap_err();
    assert!(!is(&error, StorageError::FileNotFound) && !is(&error, StorageError::FileVersionNotFound), "{error:#}");
    assert_eq!(std::fs::read(dir.child("photos/rotten/xl.meta")).unwrap(), ROTTEN_XL_META, "the broken metadata is left exactly as it was");
}

#[tokio::test]
async fn the_first_metadata_of_an_object_checks_the_volume_it_comes_from_only_when_that_volume_holds_objects() {
    let (drive, dir) = open_drive("fresh-meta-origvolume", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let mut outside = inline_upload("photos", "obj", VERSION_A, b"hello");
    outside.fresh = true;
    let error = drive
        .write_fresh_metadata(&ctx, MetaTarget { origvolume: "..", volume: "photos", path: "obj" }, outside)
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the volume an object comes from has to be a volume of this drive: {error:#}");
    assert!(!holds(&dir, "photos/obj/xl.meta"), "the write was refused before a single byte was written");

    // The system volume holds no objects, so it is never stat'ed: the write of the object goes ahead.
    let mut from_sys = inline_upload("photos", "sys-obj", VERSION_A, b"hello");
    from_sys.fresh = true;
    drive.write_fresh_metadata(&ctx, MetaTarget { origvolume: ".s3lite.sys", volume: "photos", path: "sys-obj" }, from_sys).await.unwrap();
    assert!(holds(&dir, "photos/sys-obj/xl.meta"), "an object copied out of the system volume needs no access check of it");

    // A volume of objects that is there is stat'ed and taken.
    let mut from_photos = inline_upload("photos", "obj", VERSION_A, b"hello");
    from_photos.fresh = true;
    drive.write_fresh_metadata(&ctx, MetaTarget { origvolume: "photos", volume: "photos", path: "obj" }, from_photos).await.unwrap();
    assert!(holds(&dir, "photos/obj/xl.meta"), "the first metadata of an object is written without reading an old one");
}

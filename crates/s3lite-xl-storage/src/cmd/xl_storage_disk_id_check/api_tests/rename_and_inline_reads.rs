use super::*;

#[tokio::test]
async fn a_rename_moves_the_data_directory_of_an_object_that_is_not_inline() {
    let drive = drive("rename-data", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // A healed object keeps its payload in a data directory: the rename moves the directory, not the bytes.
    let mut healed = staged_version("photos", "obj", V1, DATA_DIR);
    healed.set_healing();
    disk.write_all(&ctx, "photos".to_string(), format!(".tmp/three/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();

    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/three", "obj"), healed, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "healing replaces the object where it stands, so nothing of it is purged");

    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1")).is_file(), "the payload moved with the metadata into the object directory");
    assert!(!drive.directory.join(format!("photos/.tmp/three/{DATA_DIR}")).exists(), "the staged data directory is gone");
    let read = read_one(&disk, &ctx, "photos", "obj", V1).await;
    assert_eq!(read.data_dir, DATA_DIR, "the version names the data directory that holds its payload");
    assert_eq!(read.size, 4);
}

#[tokio::test]
async fn a_rename_into_a_name_that_is_already_a_file_of_the_bucket_is_refused() {
    let drive = drive("rename-not-dir", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    std::fs::write(drive.directory.join("photos/loose"), b"x").unwrap();

    let staged = inline_version("photos", "loose", V1, b"hello");
    let error = disk.rename_data(&ctx, rename_within("photos", ".tmp/four", "loose"), staged, RenameOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
    assert!(drive.directory.join("photos/loose").is_file(), "the file that was in the way is left alone");
    assert!(!drive.directory.join("photos/.tmp/four").exists(), "nothing was staged for a rename that was refused");
}

#[tokio::test]
async fn a_rename_onto_a_legacy_object_moves_its_old_payload_into_the_legacy_directory() {
    let drive = drive_with("rename-legacy-parts", FORMAT_LEGACY, false);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    std::fs::create_dir_all(drive.directory.join("photos/old")).unwrap();
    std::fs::write(drive.directory.join("photos/old/part.1"), b"legacy payload").unwrap();
    std::fs::write(drive.directory.join("photos/old/keep.txt"), b"other").unwrap();

    let staged = inline_version("photos", "old", V1, b"new");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/five", "old"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "a legacy object has no data directory of its own to purge");

    assert!(drive.directory.join("photos/old/legacy/part.1").is_file(), "the payload of the older format is kept under the legacy directory");
    assert!(drive.directory.join("photos/old/legacy/keep.txt").is_file(), "every entry of the object directory is moved, not only the parts");
    assert!(drive.directory.join("photos/old/xl.meta").is_file(), "the object answers with xl.meta from now on");
    assert_eq!(read_one(&disk, &ctx, "photos", "old", V1).await.size, 3, "the version that was renamed in is the current one");
}

#[tokio::test]
async fn a_rename_onto_a_legacy_xl_json_object_keeps_it_as_a_legacy_version() {
    let drive = drive_with("rename-legacy-json", FORMAT_LEGACY, false);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "old2/xl.json".to_string(), br#"{"version":"1.0.1","format":"xl","metadata":{"dataDir":"legacy"}}"#.to_vec()).await.unwrap();

    let staged = inline_version("photos", "old2", V1, b"new");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/six", "old2"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "the legacy content is preserved, never purged by the rename");

    assert!(!drive.directory.join("photos/old2/xl.json").exists(), "xl.json is renamed into xl.meta and then replaced by the new metadata");
    assert!(!drive.directory.join("photos/old2/legacy").exists(), "there is no old payload to move, so no legacy directory is made");
    assert_eq!(read_one(&disk, &ctx, "photos", "old2", V1).await.size, 3, "the version that was renamed in is the current one");
}

#[tokio::test]
async fn a_rename_onto_an_object_with_many_versions_keeps_every_one_of_them() {
    let drive = drive("rename-many", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    for i in 0..12u32 {
        let id = format!("{i:08x}-1111-4111-8111-111111111111");
        let version = inline_version("photos", "many", &id, b"x");
        disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "many"), version).await.unwrap();
    }

    let staged = inline_version("photos", "many", V3, b"new");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/seven", "many"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "a version with an id of its own replaces nothing");

    assert_eq!(read_one(&disk, &ctx, "photos", "many", V3).await.size, 3, "the renamed version is there");
    assert_eq!(read_one(&disk, &ctx, "photos", "many", "00000000-1111-4111-8111-111111111111").await.size, 1, "the versions written before it are all kept");
}

#[tokio::test]
async fn a_rename_out_of_the_multipart_volume_removes_the_directory_it_staged_in() {
    let drive = drive("rename-multipart", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    let staged_volume = drive.storage.sys.multipart().to_string();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let staged = inline_version(&staged_volume, "photos/upload-1", V1, b"hello");
    let mv = RenameMove { src: StoragePath::new(staged_volume.as_str(), "photos/upload-1"), dst: StoragePath::new("photos", "obj-nine") };
    disk.rename_data(&ctx, mv, staged, RenameOptions::default()).await.unwrap();

    assert!(drive.directory.join("photos/obj-nine/xl.meta").is_file(), "the part of an upload becomes an object of the bucket");
    assert!(!drive.directory.join(format!("{staged_volume}/photos/upload-1")).exists(), "the directory the upload staged in is removed with the metadata that moved out of it");
}

#[tokio::test]
async fn a_read_of_a_version_names_what_the_drive_cannot_find() {
    let drive = drive("read-missing", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // The original volume of a request has to exist before the drive is asked for anything.
    let loc = VersionLoc { path: StoragePath::new("photos", "one"), origvolume: "gone".to_string(), ..Default::default() };
    let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume name that can name no directory is refused without touching the disk.
    for volume in ["", ".", "..", "../etc"] {
        let loc = VersionLoc { path: StoragePath::new(volume, "one"), ..Default::default() };
        let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
        assert!(is(&error, StorageError::VolumeNotFound), "{volume:?}: {error:#}");
    }

    // A name segment longer than the file system allows is refused before the path is opened.
    let loc = VersionLoc { path: StoragePath::new("photos", &"x".repeat(256)), ..Default::default() };
    let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A volume of a legal name that the drive does not hold: the object is missing because its bucket is.
    let loc = VersionLoc { path: StoragePath::new("no-such-volume", "one"), ..Default::default() };
    let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // The current version of a missing object is a missing file; a version named by its id is a missing version.
    let error = storage.read_version(&ctx, &VersionLoc { path: StoragePath::new("photos", "one"), ..Default::default() }, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    let error = storage.read_version(&ctx, &VersionLoc { path: StoragePath::new("photos", "one"), version_id: V1.to_string(), ..Default::default() }, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");
}

#[tokio::test]
async fn a_read_that_asks_for_the_payload_returns_the_inline_data_of_a_version() {
    let drive = drive("read-inline", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "small.txt", inline_version("photos", "small.txt", V1, b"body")).await;

    // Without the payload the drive answers the metadata alone.
    let meta = one_version(&storage, &ctx, "small.txt", V1, false).await.unwrap();
    assert_eq!((meta.size, meta.name.as_str(), meta.version_id.as_str()), (4, "small.txt", V1));
    assert!(meta.data.is_none(), "the payload stays in xl.meta until it is asked for");

    // With the payload it comes back, and the version is reported as inline: no part file of it exists.
    let full = one_version(&storage, &ctx, "small.txt", V1, true).await.unwrap();
    assert_eq!(full.data.as_deref(), Some(&b"body"[..]), "the payload of an inline version is read along");
    assert!(full.inline_data(), "the drive marks the version inline, so no later read looks for a part file");
}

#[tokio::test]
async fn a_delete_marker_asked_for_with_its_payload_answers_without_one() {
    let drive = drive("read-marker", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut marker = new_file_info("gone.txt", 4, 2);
    marker.volume = "photos".to_string();
    marker.name = "gone.txt".to_string();
    marker.version_id = V1.to_string();
    marker.deleted = true;
    marker.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    put_version(&storage, &ctx, "gone.txt", marker).await;

    let read = one_version(&storage, &ctx, "gone.txt", V1, true).await.unwrap();
    assert!(read.deleted, "the marker is still a marker when its data is asked for");
    assert_eq!(read.size, 0);
    assert!(read.data.is_none(), "a delete marker has no payload");
    assert!(!read.inline_data(), "healing a delete marker does not manufacture an inline-data key for it");
}

#[tokio::test]
async fn the_part_of_a_small_version_on_the_disk_is_read_along_with_the_metadata() {
    let drive = drive("read-part", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "obj", inline_part_version("obj", V1, DATA_DIR, b"stale")).await;
    put_file(&drive.directory, "photos", &format!("obj/{DATA_DIR}/part.1"), b"on disk");

    let read = one_version(&storage, &ctx, "obj", V1, true).await.unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"on disk"[..]), "the part on the disk wins over the copy kept in xl.meta");
    assert!(!read.inline_data(), "the payload of this version is on the disk, not in its metadata");
}

#[tokio::test]
async fn a_version_that_names_a_part_the_drive_does_not_have_is_a_missing_file() {
    let drive = drive("read-part-gone", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "obj", staged_version("photos", "obj", V1, DATA_DIR)).await;

    let error = one_version(&storage, &ctx, "obj", V1, true).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // The same metadata is read without a complaint as long as the payload is not asked for.
    assert_eq!(one_version(&storage, &ctx, "obj", V1, false).await.unwrap().size, 4);
}

#[tokio::test]
async fn a_part_bigger_than_the_inline_block_of_the_host_is_not_read_along() {
    let drive = drive("read-part-big", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut version = inline_part_version("obj", V1, DATA_DIR, b"stale");
    version.size = 600 * 1024;
    version.parts = vec![ObjectPartInfo { number: 1, size: 600 * 1024, actual_size: 600 * 1024, mod_time: version.mod_time, ..Default::default() }];
    put_version(&storage, &ctx, "obj", version).await;
    put_file(&drive.directory, "photos", &format!("obj/{DATA_DIR}/part.1"), &vec![b'x'; 600 * 1024]);

    let read = one_version(&storage, &ctx, "obj", V1, true).await.unwrap();
    assert!(read.data.is_none(), "a shard bigger than the inline block is left on the disk for the object layer to stream");
}

#[tokio::test]
async fn a_host_without_an_inline_block_falls_back_to_one_hundred_twenty_eight_kibibytes() {
    let drive = drive_with_inline("read-inline-block", FORMAT, false, 0, false, false);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "obj", inline_part_version("obj", V1, DATA_DIR, b"stale")).await;
    put_file(&drive.directory, "photos", &format!("obj/{DATA_DIR}/part.1"), b"on disk");

    let read = one_version(&storage, &ctx, "obj", V1, true).await.unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"on disk"[..]), "an unset inline block still reads a small part along, so it is not read as zero");
}

#[tokio::test]
async fn the_payload_of_a_transitioned_or_multi_part_object_is_not_read_along() {
    let drive = drive("read-no-part", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // A transitioned object: its content lives on another tier, not on this drive.
    let mut moved = inline_part_version("moved", V1, DATA_DIR, b"stale");
    moved.transition_status = "GLACIER".to_string();
    put_version(&storage, &ctx, "moved", moved).await;
    put_file(&drive.directory, "photos", &format!("moved/{DATA_DIR}/part.1"), b"on disk");
    let read = one_version(&storage, &ctx, "moved", V1, true).await.unwrap();
    assert!(read.data.is_none(), "a transitioned version is never read from the part left behind");

    // An object of more than one part: its payload is streamed, not carried in the metadata answer.
    let mut many = inline_part_version("many", V1, DATA_DIR, b"stale");
    many.size = 8;
    many.parts = vec![
        ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: many.mod_time, ..Default::default() },
        ObjectPartInfo { number: 2, size: 4, actual_size: 4, mod_time: many.mod_time, ..Default::default() },
    ];
    put_version(&storage, &ctx, "many", many).await;
    put_file(&drive.directory, "photos", &format!("many/{DATA_DIR}/part.1"), b"on disk");
    let read = one_version(&storage, &ctx, "many", V1, true).await.unwrap();
    assert!(read.data.is_none(), "only an object of exactly one part has its payload read along");
}

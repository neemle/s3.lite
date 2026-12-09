use super::*;

#[tokio::test]
async fn a_drive_checks_the_parts_of_an_object_and_reads_their_metadata() {
    let drive = drive("parts", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), version.clone()).await.unwrap();

    // CheckParts looks for <object>/<data dir>/part.N: a data directory that is not there answers for every part.
    let mut on_disk = version.clone();
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();
    let checked = disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // The part is found once its file exists and is not shorter than the shard the metadata announces.
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), vec![b'x'; 4096]).await.unwrap();
    let checked = disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_SUCCESS]);

    // A part size below zero cannot be satisfied by any file: the whole answer is refused.
    let mut negative = on_disk.clone();
    negative.parts[0].size = -1;
    let error = disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), negative.clone()).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "{error:#}");
    let error = disk.verify_file(&ctx, "photos".to_string(), "obj".to_string(), negative).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "{error:#}");

    // VerifyFile reads every part and checks it: a part that is not there is reported, it is not fatal.
    let mut elsewhere = on_disk.clone();
    elsewhere.data_dir = OTHER_DIR.to_string();
    let verified = disk.verify_file(&ctx, "photos".to_string(), "obj".to_string(), elsewhere).await.unwrap();
    assert_eq!(verified.results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // ReadParts answers one entry per requested metadata file and names the part of its name.
    let missing = disk.read_parts(&ctx, "photos".to_string(), vec![format!("obj/{OTHER_DIR}/part.7.meta")]).await.unwrap();
    assert_eq!(missing.len(), 1);
    let info = missing[0].clone().unwrap();
    assert_eq!(info.number, 7, "the part number comes from the name of the metadata file");
    assert!(!info.error.is_empty(), "a part whose metadata cannot be read says why: {info:?}");

    let stored = ObjectPartInfo { number: 2, size: 7, actual_size: 7, mod_time: version.mod_time, ..Default::default() };
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.2"), vec![b'y'; 7]).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.2.meta"), stored.encode_msg(Vec::new())).await.unwrap();
    let read = disk.read_parts(&ctx, "photos".to_string(), vec![format!("obj/{DATA_DIR}/part.2.meta")]).await.unwrap();
    let info = read[0].as_ref().unwrap();
    assert_eq!((info.number, info.size, info.actual_size), (2, 7, 7), "the part metadata comes back as it was written");
    assert_eq!(info.mod_time, version.mod_time);
    assert!(info.error.is_empty(), "{:?}", info.error);

    // UpdateMetadata changes the metadata of one version: nothing to update is a bad request, an unknown version is not there.
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), FileInfo::default(), UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "an update without metadata is refused: {error:#}");
    let mut unknown = version.clone();
    unknown.version_id = V2.to_string();
    unknown.metadata = HashMap::from([("author".to_string(), "pavel".to_string())]);
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), unknown, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");

    let mut updated = version.clone();
    updated.metadata = HashMap::from([("author".to_string(), "pavel".to_string())]);
    disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), updated, UpdateMetadataOpts::default()).await.unwrap();
    let read = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "obj"), ..Default::default() }, ReadOptions::default()).await.unwrap();
    assert_eq!(read.metadata.get("author").map(String::as_str), Some("pavel"), "the user metadata of the version is the one written");
    assert_eq!(read.size, 5, "the update left the payload of the version alone");

    // CleanAbandonedData drops the UUID-named data directories the metadata of the object does not reference.
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{OTHER_DIR}/part.1"), b"orphan".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "obj/not-a-uuid/part.1".to_string(), b"kept".to_vec()).await.unwrap();
    disk.clean_abandoned_data(&ctx, "photos".to_string(), "obj".to_string()).await.unwrap();
    assert!(!drive.directory.join("photos").join("obj").join(OTHER_DIR).exists(), "the stray data directory of the object is gone");
    assert!(!drive.directory.join("photos").join("obj").join(DATA_DIR).exists(), "so is the one the metadata stopped naming");
    assert!(drive.directory.join("photos").join("obj").join("not-a-uuid").exists(), "a directory with a name that is not a version id is none of its business");
    disk.clean_abandoned_data(&ctx, String::new(), String::new()).await.unwrap();
}

#[tokio::test]
async fn a_drive_deletes_and_moves_the_files_and_versions_of_a_bucket() {
    let drive = drive("moves", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // Delete takes the file and the parents that became empty with it.
    disk.write_all(&ctx, "photos".to_string(), "a/b/c.txt".to_string(), b"x".to_vec()).await.unwrap();
    disk.delete(&ctx, "photos".to_string(), "a/b/c.txt".to_string(), DeleteOptions::default()).await.unwrap();
    assert!(!drive.directory.join("photos").join("a").exists(), "the empty parents of the file go with it");

    // DeleteBulk takes the files only: it is the fast path of multipart cleanup.
    disk.write_all(&ctx, "photos".to_string(), "m/one".to_string(), b"1".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "m/two".to_string(), b"2".to_vec()).await.unwrap();
    disk.delete_bulk(&ctx, "photos".to_string(), vec!["m/one".to_string(), "m/two".to_string()]).await.unwrap();
    assert!(!drive.directory.join("photos").join("m").join("one").exists());
    assert!(drive.directory.join("photos").join("m").exists(), "a bulk delete leaves the parent directory alone");
    let error = disk.delete_bulk(&ctx, "nowhere".to_string(), vec!["one".to_string()]).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // RenameFile moves a file; a file and a directory are not the same kind of thing.
    disk.write_all(&ctx, "photos".to_string(), "from.txt".to_string(), b"body".to_vec()).await.unwrap();
    disk.rename_file(&ctx, RenameMove { src: StoragePath::new("photos", "from.txt"), dst: StoragePath::new("photos", "to.txt") }).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "to.txt".to_string()).await.unwrap(), b"body".to_vec());
    let error = disk.rename_file(&ctx, RenameMove { src: StoragePath::new("photos", "to.txt"), dst: StoragePath::new("photos", "folder/") }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a file is not renamed onto a directory: {error:#}");

    // RenamePart moves a part and writes its metadata next to it.
    disk.write_all(&ctx, "photos".to_string(), "stage/part.1".to_string(), b"part".to_vec()).await.unwrap();
    disk.rename_part(&ctx, RenameMove { src: StoragePath::new("photos", "stage/part.1"), dst: StoragePath::new("photos", "upload/part.1") }, b"meta".to_vec(), String::new()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "upload/part.1".to_string()).await.unwrap(), b"part".to_vec());
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "upload/part.1.meta".to_string()).await.unwrap(), b"meta".to_vec());
    let error = disk.rename_part(&ctx, RenameMove { src: StoragePath::new("photos", "stage/"), dst: StoragePath::new("photos", "upload/") }, Vec::new(), String::new()).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "RenamePart moves a file, never a directory: {error:#}");

    // RenameData puts the staged version of an object into its place and counts as a write of the drive.
    let staged = inline_version("photos", "staged/obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "staged/obj"), staged.clone()).await.unwrap();
    let writes = disk.total_writes.load(Ordering::SeqCst);
    let response = disk
        .rename_data(&ctx, RenameMove { src: StoragePath::new("photos", "staged/obj"), dst: StoragePath::new("photos", "moved/obj") }, staged.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert!(response.sign.is_empty(), "a version list of one version carries no signature");
    let read = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "moved/obj"), ..Default::default() }, ReadOptions::default()).await.unwrap();
    assert_eq!((read.version_id.as_str(), read.size), (V1, 5), "the object is where the rename put it");
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes + 1, "renaming data is a write of the drive");

    // DeleteVersion counts by what it did: a delete marker is a write, a removed version is a delete.
    let mut marker = inline_version("photos", "gone", V1, b"");
    marker.deleted = true;
    marker.size = 0;
    marker.data = None;
    marker.parts = Vec::new();
    let writes = disk.total_writes.load(Ordering::SeqCst);
    let deletes = disk.total_deletes.load(Ordering::SeqCst);
    let error = disk.delete_version(&ctx, StoragePath::new("photos", "gone"), marker.clone(), DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "an object that is not on the drive gets no delete marker unless the request forces one: {error:#}");
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes, "a refused DeleteVersion counts no write");
    assert_eq!(disk.total_deletes.load(Ordering::SeqCst), deletes, "a refused DeleteVersion counts no delete");
    disk.delete_version(&ctx, StoragePath::new("photos", "gone"), marker, DeleteVersionOpts { force_del_marker: true, opts: DeleteOptions::default() }).await.unwrap();
    assert!(drive.directory.join("photos").join("gone").join("xl.meta").exists(), "the forced marker is written as the xl.meta of the object");
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes + 1, "a delete marker is a write, not a delete");
    assert_eq!(disk.total_deletes.load(Ordering::SeqCst), deletes);

    disk.delete_version(&ctx, StoragePath::new("photos", "moved/obj"), read, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert_eq!(disk.total_deletes.load(Ordering::SeqCst), deletes + 1, "removing a version is a delete");
    assert!(!drive.directory.join("photos").join("moved").join("obj").exists(), "the object of the last removed version is gone from the drive");
    let error = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "moved/obj"), ..Default::default() }, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "with its last version gone the object itself is not there anymore: {error:#}");

    // The write of a rename that is being undone is taken back from the counter.
    let staged_again = inline_version("photos", "undo/obj", V2, b"second");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "undo/obj"), staged_again.clone()).await.unwrap();
    let undo = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions { undo_write: true, ..Default::default() } };
    let writes = disk.total_writes.load(Ordering::SeqCst);
    disk.delete_version(&ctx, StoragePath::new("photos", "undo/obj"), staged_again, undo).await.unwrap();
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes - 1, "an undone write gives one write back");
}

#[tokio::test]
async fn the_versions_of_an_object_are_removed_one_at_a_time() {
    let drive = drive("versions", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let first = inline_version("photos", "obj", V1, b"first");
    let second = inline_version("photos", "obj", V2, b"second");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), first.clone()).await.unwrap();
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), second.clone()).await.unwrap();
    let at = |version: &str| VersionLoc { path: StoragePath::new("photos", "obj"), version_id: version.to_string(), ..Default::default() };
    assert_eq!(disk.read_version(&ctx, at(V1), ReadOptions::default()).await.unwrap().size, 5, "the drive holds the first version");
    assert_eq!(disk.read_version(&ctx, at(V2), ReadOptions::default()).await.unwrap().size, 6, "and the second one");

    // DeleteVersions answers one entry per object it was given: the named version goes, the other stays.
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![first.clone()], ..Default::default() }], DeleteOptions::default()).await;
    assert_eq!(errors.len(), 1, "one answer per object");
    assert!(errors[0].is_none(), "the named version is removed: {:?}", errors[0]);
    let error = disk.read_version(&ctx, at(V1), ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "the removed version is not there anymore: {error:#}");
    assert_eq!(disk.read_version(&ctx, at(V2), ReadOptions::default()).await.unwrap().size, 6, "the version that was not named stays");
    assert!(drive.directory.join("photos").join("obj").join("xl.meta").exists(), "xl.meta stays while a version is left");

    // A version the metadata does not name is ignored: the call answers no error.
    let ghost = inline_version("photos", "obj", V3, b"ghost");
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![ghost], ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "a version that is not in the metadata is not an error: {:?}", errors[0]);
    assert_eq!(disk.read_version(&ctx, at(V2), ReadOptions::default()).await.unwrap().size, 6, "and it removed nothing");

    // The last version takes xl.meta and the directory of the object with it.
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![second], ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "{:?}", errors[0]);
    assert!(!drive.directory.join("photos").join("obj").exists(), "the object of the last removed version is gone");

    // An object without metadata is answered once per requested object.
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![
        FileInfoVersions { name: "missing".to_string(), ..Default::default() },
        FileInfoVersions { name: "also-missing".to_string(), ..Default::default() },
    ], DeleteOptions::default()).await;
    assert_eq!(errors.len(), 2, "one answer per object");
    for error in errors {
        let error = error.unwrap();
        assert!(is(&error, StorageError::FileNotFound), "an object that is not on the drive: {error:#}");
    }
}

#[tokio::test]
async fn the_data_directory_of_a_removed_version_leaves_the_object() {
    let drive = drive("datadir", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // One version keeps its payload in a data directory of its own, the other is inline.
    let mut staged = inline_version("photos", "obj", V1, b"");
    staged.data = None;
    staged.data_dir = DATA_DIR.to_string();
    staged.size = 4;
    staged.parts = vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: staged.mod_time, ..Default::default() }];
    let kept = inline_version("photos", "obj", V2, b"kept");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), staged.clone()).await.unwrap();
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), kept.clone()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();
    assert!(drive.directory.join("photos").join("obj").join(DATA_DIR).is_dir(), "the payload of the version lives in its data directory");

    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![staged], ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "{:?}", errors[0]);
    assert!(!drive.directory.join("photos").join("obj").join(DATA_DIR).exists(), "the data directory of the removed version goes with it");
    assert!(drive.directory.join("photos").join("obj").join("xl.meta").exists(), "the object stays for the version that is left");
    assert_eq!(disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "obj"), version_id: V2.to_string(), ..Default::default() }, ReadOptions::default()).await.unwrap().size, 4);
}

#[tokio::test]
async fn an_object_of_a_legacy_drive_is_removed_with_its_xl_json() {
    let drive = drive_with("legacy", FORMAT_LEGACY, false);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "old/xl.json".to_string(), br#"{"version":"1.0.1","format":"xl"}"#.to_vec()).await.unwrap();

    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "old".to_string(), ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "the metadata of a legacy object is read from xl.json: {:?}", errors[0]);
    assert!(!drive.directory.join("photos").join("old").exists(), "the whole directory of a legacy object goes, its xl.json with it");

    // DeleteVersion of a legacy object asks nothing of a transition a legacy object cannot hold, and otherwise removes the file.
    disk.write_all(&ctx, "photos".to_string(), "old2/xl.json".to_string(), br#"{"version":"1.0.1","format":"xl"}"#.to_vec()).await.unwrap();
    let mut expiring = inline_version("photos", "old2", V1, b"x");
    expiring.expire_restored = true;
    disk.delete_version(&ctx, StoragePath::new("photos", "old2"), expiring, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert!(drive.directory.join("photos").join("old2").join("xl.json").exists(), "a legacy object holds no finished transition, so nothing is removed");

    let gone = inline_version("photos", "old2", V1, b"x");
    disk.delete_version(&ctx, StoragePath::new("photos", "old2"), gone, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert!(!drive.directory.join("photos").join("old2").exists(), "without the transition the legacy metadata is deleted");
}

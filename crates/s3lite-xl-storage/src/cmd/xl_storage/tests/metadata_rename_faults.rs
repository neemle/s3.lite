use super::*;

#[tokio::test]
async fn a_batch_of_version_deletions_of_a_call_that_is_over_names_every_version_it_did_not_delete() {
    let (storage, _dir) = open_drive("delete-versions-canceled", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let canceled = Ctx::background().child();
    canceled.cancel();
    let versions = vec![
        s3lite_types::cmd::FileInfoVersions { volume: "photos".to_string(), name: "a".to_string(), versions: vec![new_file_info("a", 4, 2)], free_versions: Vec::new(), latest_mod_time: Default::default() },
        s3lite_types::cmd::FileInfoVersions { volume: "photos".to_string(), name: "b".to_string(), versions: vec![new_file_info("b", 4, 2)], free_versions: Vec::new(), latest_mod_time: Default::default() },
    ];
    let errors = storage.delete_versions(&canceled, "photos", versions, s3lite_types::cmd::DeleteOptions::default()).await;
    assert_eq!(errors.len(), 2, "the caller gets one answer per object it named");
    for error in errors {
        let error = error.expect("an object of a call that is over is answered, not left blank");
        assert!(s3lite_errkit::has(&error, &s3lite_ctx::CtxError::Canceled), "the drive says the call is over instead of deleting: {error:#}");
    }
}

#[tokio::test]
async fn the_metadata_a_delete_reads_for_a_version_is_read_the_way_the_delete_sees_it() {
    let (storage, dir) = open_drive("delete-meta", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    let volume_dir = storage.get_vol_dir("photos").unwrap();

    // The system bucket is never access-checked: an object of it that is not there is an empty metadata
    // read, not a missing file, because there is nothing for the delete to remove.
    let sys_dir = storage.get_vol_dir(".s3lite.sys").unwrap();
    let (buffer, legacy) = storage.read_meta_for_delete_versions(&ctx, ".s3lite.sys", &sys_dir, "absent").unwrap();
    assert!(buffer.is_empty() && !legacy, "a system object that is not there has no metadata to delete");

    // A name no file system can hold is refused before the drive reads anything.
    let error = storage.read_meta_for_delete_versions(&ctx, "photos", &volume_dir, &"m".repeat(256)).unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENAMETOOLONG), "a name the file system cannot hold is answered by the file system, and the delete does not mistake it for a missing object: {error:#}");

    // The data directory of a removed version is refused by name before it is put in the trash.
    let error = storage.trash_version_data_dir(&"n".repeat(256)).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A volume the drive does not hold, and an object whose xl.meta is no metadata of this format.
    let error = storage.delete_file_versions(&ctx, "", "obj", &[new_file_info("obj", 4, 2)]).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    std::fs::create_dir_all(dir.child("photos/broken")).unwrap();
    std::fs::write(dir.child("photos/broken/xl.meta"), b"not xl metadata at all").unwrap();
    let error = storage.delete_file_versions(&ctx, "photos", "broken", &[new_file_info("broken", 4, 2)]).await.unwrap_err();
    assert!(!is(&error, StorageError::FileNotFound), "unreadable metadata is reported as such, not taken for a missing object: {error:#}");
}

#[tokio::test]
async fn a_rename_of_a_call_that_is_already_over_is_refused_before_anything_is_staged() {
    let (drive, dir) = open_drive("rename-canceled", FORMAT);
    let live = Ctx::background();
    drive.make_vol(&live, "photos").await.unwrap();

    let canceled = Ctx::background().child();
    canceled.cancel();

    let error = drive
        .rename_data(&canceled, &rename_within("photos", ".tmp/ten", "gone"), inline_upload("photos", ".tmp/ten", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "context canceled", "the drive refuses to commit the rename of a call that is over: {error:#}");

    assert!(!holds(&dir, "photos/gone"), "nothing of a refused rename is written");
    assert!(!holds(&dir, "photos/.tmp"), "not even the metadata it would have staged");
}

#[tokio::test]
async fn a_rename_that_cannot_write_the_metadata_it_stages_keeps_the_answer_of_the_file_system() {
    let (drive, dir) = open_drive("rename-stage", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/.tmp/staged")).unwrap();
    std::os::unix::fs::symlink("xl.meta", dir.child("photos/.tmp/staged/xl.meta")).unwrap();

    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/staged", "final"), inline_upload("photos", ".tmp/staged", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "the staged name is a symbolic link naming itself, so its metadata cannot be written: {error:#}");
    assert!(!holds(&dir, "photos/final"), "the object of a rename that could not stage its metadata is not made");
}

#[tokio::test]
async fn a_rename_of_an_object_whose_data_directory_is_not_on_the_drive_leaves_no_empty_prefix() {
    let (drive, dir) = open_drive("rename-data-gone", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // A version whose payload lives in a data directory of its own; that directory is not on this drive.
    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/eleven", "obj"), staged_upload("photos", "obj", VERSION_A, DATA_A), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "the payload that has to move is not on the drive: {error:#}");

    assert!(std::path::Path::new(&dir.child("photos/.tmp/eleven/xl.meta")).is_file(), "the metadata staged under the staged name stays for the caller");
    assert!(!holds(&dir, &format!("photos/obj/{DATA_A}")), "the data directory the rename was asked to make is not left behind");
    assert!(!holds(&dir, "photos/obj"), "and the empty object directory the rename made is taken back with it");
}

#[tokio::test]
async fn a_rename_that_cannot_keep_the_metadata_of_the_version_it_replaces_says_why() {
    let (drive, dir) = open_drive("rename-backup", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let replaced = staged_upload("photos", "obj", "", DATA_A);
    drive.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, replaced).await.unwrap();
    // The data directory the replaced version names is a plain file: the backup of its metadata has nowhere to go.
    std::fs::write(dir.child(format!("photos/obj/{DATA_A}").as_str()), b"not a directory").unwrap();

    let fresh = inline_upload("photos", "obj", "", b"fresh");
    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/twelve", "obj"), fresh, s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "the parent the backup has to be written into is not a directory: {error:#}");

    assert!(!holds(&dir, &format!("photos/obj/{DATA_A}/xl.meta.bkp")), "no backup of the replaced metadata was written");
    let read = drive.read_version(&ctx, &s3lite_ports::ports::storage::VersionLoc { path: StoragePath::new("photos", "obj"), ..Default::default() }, ReadOptions::default()).await.unwrap();
    assert_eq!(read.size, 4, "the object still answers with the version that was there before the refused rename");
}

#[tokio::test]
async fn a_rename_that_lost_the_metadata_it_staged_reports_a_failed_commit_and_not_a_missing_object() {
    let (drive, dir) = open_drive("commit-missing", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let mv = rename_within("photos", ".tmp/thirteen", "obj");
    let staged = inline_upload("photos", ".tmp/thirteen", VERSION_A, b"hello");
    // The state of a rename between the stage and the commit with the staged xl.meta gone: the paths are resolved,
    // the destination is not made yet, and the file the commit has to move is not on the drive.
    let mut state = drive.plan_rename(&mv, &staged).unwrap();
    state.set_dst_buf(Vec::new());
    let error = drive.commit_meta_file(&state).await.unwrap_err();
    assert!(is(&error, StorageError::CommitMetaMissing), "a metadata lost between the stage and the commit is a write failure, not a missing object: {error:#}");
    assert!(!holds(&dir, "photos/obj"), "the object directory the failed commit made is taken back with it");
}

#[tokio::test]
async fn a_rename_whose_final_name_the_file_system_cannot_walk_into_keeps_its_own_answer() {
    let (drive, dir) = open_drive("commit-loop", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/loop")).unwrap();
    std::os::unix::fs::symlink("loop", dir.child("photos/loop/loop")).unwrap();

    let mv = rename_within("photos", ".tmp/fourteen", "loop/loop/obj");
    let staged = inline_upload("photos", ".tmp/fourteen", VERSION_A, b"hello");
    // The commit of a rename whose final name passes through a symbolic link that names itself: the metadata is
    // staged under the staged name, and the destination can never be reached.
    let mut state = drive.plan_rename(&mv, &staged).unwrap();
    state.set_dst_buf(Vec::new());
    let mut meta = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    meta.add_version(staged.clone()).unwrap();
    let new_dst_buf = meta.append_to(s3lite_types::cmd::meta_data_pool_get()).unwrap();

    let error = drive.commit_rename(&ctx, &state, &new_dst_buf).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "a final name the file system cannot walk into is not a missing metadata: {error:#}");
    assert!(!is(&error, StorageError::CommitMetaMissing), "the staged metadata is on the drive, so this is not a lost commit");
    assert!(std::path::Path::new(&dir.child("photos/loop/loop")).is_symlink(), "the symbolic link in the way is left alone");
    assert!(std::path::Path::new(&dir.child("photos/.tmp/fourteen/xl.meta")).is_file(), "the metadata the commit staged under the old name stays there for the caller");
}

// ---------------------------------------------------------------------------------------------
// What `plan_rename` refuses before it resolves a single path, what it decides about the payload
// of the rename, and what the metadata already sitting at the destination decides about the whole
// rename - including a drive of the old format, whose `xl.json` is moved into place first.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_rename_whose_volume_names_no_directory_is_refused_before_any_path_is_resolved() {
    let (drive, _dir) = open_drive("plan-no-volume", FORMAT);
    let staged = inline_upload("photos", ".tmp/one", VERSION_A, b"hello");

    let error = err_of(drive.plan_rename(&RenameMove { src: StoragePath::new("", ".tmp/one"), dst: StoragePath::new("photos", "obj") }, &staged));
    assert!(is(&error, StorageError::VolumeNotFound), "the source of a rename must name a volume of the drive: {error:#}");

    let error = err_of(drive.plan_rename(&RenameMove { src: StoragePath::new("photos", ".tmp/one"), dst: StoragePath::new("", "obj") }, &staged));
    assert!(is(&error, StorageError::VolumeNotFound), "so must the destination: {error:#}");
}

#[test]
fn a_rename_of_a_volume_that_is_not_a_directory_of_the_drive_names_the_volume() {
    let (drive, dir) = open_drive("plan-volume-access", FORMAT);
    std::fs::create_dir(dir.child("photos")).unwrap();
    let staged = inline_upload("photos", ".tmp/two", VERSION_A, b"hello");

    let error = err_of(drive.plan_rename(&RenameMove { src: StoragePath::new("absent", ".tmp/two"), dst: StoragePath::new("photos", "obj") }, &staged));
    assert!(is(&error, StorageError::VolumeNotFound), "the drive never held the volume the rename reads from: {error:#}");

    let error = err_of(drive.plan_rename(&RenameMove { src: StoragePath::new("photos", ".tmp/two"), dst: StoragePath::new("absent", "obj") }, &staged));
    assert!(is(&error, StorageError::VolumeNotFound), "nor the volume it would write to: {error:#}");
}

#[test]
fn a_rename_of_a_name_no_file_system_can_hold_is_refused_on_the_side_that_carries_it() {
    let (drive, dir) = open_drive("plan-name-length", FORMAT);
    std::fs::create_dir(dir.child("photos")).unwrap();
    let long = "l".repeat(256);
    let staged = inline_upload("photos", &long, VERSION_A, b"hello");

    let error = err_of(drive.plan_rename(&rename_within("photos", &long, "obj"), &staged));
    assert!(is(&error, StorageError::FileNameTooLong), "the name the rename reads from is longer than any file system: {error:#}");

    let error = err_of(drive.plan_rename(&rename_within("photos", ".tmp/three", &long), &staged));
    assert!(is(&error, StorageError::FileNameTooLong), "so is the name it would write to: {error:#}");
}

#[test]
fn the_payload_of_a_rename_has_to_be_moved_only_when_it_names_a_data_directory_and_carries_no_bytes() {
    let (drive, dir) = open_drive("plan-inline-state", FORMAT);
    std::fs::create_dir(dir.child("photos")).unwrap();
    let mv = rename_within("photos", ".tmp/four", "obj");

    let state = drive.plan_rename(&mv, &staged_upload("photos", "obj", VERSION_A, DATA_A)).unwrap();
    assert!(state.data_not_inline, "a version whose payload lives in a data directory and is not in the request has to have that directory moved");

    let mut both = inline_upload("photos", "obj", VERSION_A, b"hello");
    both.data_dir = DATA_A.to_string();
    let state = drive.plan_rename(&mv, &both).unwrap();
    assert!(!state.data_not_inline, "a version that names a data directory and still carries its bytes keeps them in the metadata");

    let state = drive.plan_rename(&mv, &inline_upload("photos", "obj", VERSION_A, b"hello")).unwrap();
    assert!(!state.data_not_inline, "a version with no data directory at all has no payload to move");
}

#[test]
fn the_metadata_of_a_destination_the_file_system_cannot_read_keeps_its_own_answer() {
    let (drive, dir) = open_drive("dst-meta-unreadable", FORMAT);
    std::fs::create_dir_all(dir.child("photos/loop")).unwrap();
    std::os::unix::fs::symlink("loop", dir.child("photos/loop/loop")).unwrap();

    // The destination name walks through a symbolic link that names itself.
    let mv = rename_within("photos", ".tmp/five", "loop/loop/obj");
    let state = drive.plan_rename(&mv, &inline_upload("photos", ".tmp/five", VERSION_A, b"hello")).unwrap();
    let error = drive.read_dst_meta(&state, false).unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "a destination the file system cannot walk into is neither a missing metadata nor a wrong parent: {error:#}");

    // The metadata of the destination is a directory: reading it is the answer of the file system as well.
    std::fs::create_dir_all(dir.child("photos/obj/xl.meta")).unwrap();
    let mv = rename_within("photos", ".tmp/six", "obj");
    let state = drive.plan_rename(&mv, &inline_upload("photos", ".tmp/six", VERSION_A, b"hello")).unwrap();
    let error = drive.read_dst_meta(&state, false).unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "a metadata that is a directory is a missing file, not a destination that is free: {error:#}");
}

#[tokio::test]
async fn a_legacy_rename_that_cannot_move_the_legacy_data_of_the_destination_rolls_the_move_back() {
    let (drive, dir) = open_drive("legacy-move-fail", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // An object of the old layout sits at the destination: a part file of its payload in the object directory,
    // and a legacy data directory that already holds a directory of that part's name. There is no xl.meta and no
    // xl.json, so the drive has to look at the entries of the directory to learn that legacy data is there.
    std::fs::create_dir_all(dir.child("photos/obj/legacy/part.1")).unwrap();
    std::fs::write(dir.child("photos/obj/part.1"), b"legacy payload").unwrap();

    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/seven", "obj"), inline_upload("photos", ".tmp/seven", VERSION_A, b"hello"), s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "a part that is a file cannot be moved into a directory of the same name: {error:#}");
    assert!(!std::path::Path::new(&dir.child("photos/obj/legacy")).exists(), "the legacy data directory of the failed transaction is taken back by the roll-back");
    assert!(std::path::Path::new(&dir.child("photos/obj/part.1")).is_file(), "the part the rename could not move stays where it was");
    assert!(!std::path::Path::new(&dir.child("photos/obj/xl.meta")).exists(), "nothing of the refused version ever reached the metadata name");
}

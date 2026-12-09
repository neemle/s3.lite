use super::*;

#[tokio::test]
async fn the_counters_of_a_drive_that_no_longer_holds_its_format_file_are_not_written() {
    let (storage, dir) = open_drive("counters-format-gone", FORMAT);

    // The counters of writes and deletes live in extended attributes of format.json. A drive that no
    // longer holds that file cannot store them, and the caller is told what the file system answered
    // instead of the count being lost without a word.
    std::fs::remove_file(dir.child(".s3lite.sys/format.json")).unwrap();
    let error = storage.set_delete_attribute(7).unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOENT), "the delete counter has nowhere to go: {error:#}");
    let error = storage.set_write_attribute(9).unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOENT), "the write counter has nowhere to go: {error:#}");
}

#[tokio::test]
async fn a_drive_whose_format_file_was_replaced_by_a_directory_is_told_its_backend_is_broken() {
    let (storage, dir) = open_drive("format-now-a-dir", FORMAT);
    assert_eq!(storage.get_disk_id().unwrap(), DISK_ID, "the drive starts as a formatted one");

    // The file the drive remembers is gone and a directory stands in its place. The remembered file no
    // longer matches what is there, so the drive reads the format file again and the read answers
    // that it is a directory: neither a missing file nor a refused access, so the backend is broken.
    std::fs::remove_file(dir.child(".s3lite.sys/format.json")).unwrap();
    std::fs::create_dir(dir.child(".s3lite.sys/format.json")).unwrap();
    {
        let mut state = storage.lock_exclusive();
        state.format_last_check = s3lite_time::Timestamp::default();
    }

    let error = storage.get_disk_id().unwrap_err();
    assert!(is(&error, StorageError::CorruptedBackend), "a directory where the format file was is a broken backend: {error:#}");
}

#[tokio::test]
async fn a_drive_whose_format_file_was_replaced_by_one_naming_an_unknown_disk_stops_answering_its_id() {
    let (storage, dir) = open_drive("format-replaced-unknown", FORMAT);
    assert_eq!(storage.get_disk_id().unwrap(), DISK_ID, "the drive starts knowing its ID");

    // A different file (a new inode) that names a disk the sets of the layout do not hold: the drive
    // sees that its format file changed, reads it, and cannot find itself in what it says.
    let foreign = FORMAT.replace(r#""this":"disk-a""#, r#""this":"disk-z""#);
    std::fs::write(dir.child(".s3lite.sys/next-format.json"), &foreign).unwrap();
    std::fs::rename(dir.child(".s3lite.sys/next-format.json"), dir.child(".s3lite.sys/format.json")).unwrap();
    {
        let mut state = storage.lock_exclusive();
        state.format_last_check = s3lite_time::Timestamp::default();
    }

    let error = storage.get_disk_id().unwrap_err();
    assert!(error.to_string().contains("not found"), "the new format.json names a disk its own sets do not hold: {error:#}");
    assert_eq!(storage.r_lock().disk_id, DISK_ID, "the drive keeps the ID it had until a new one is settled");
}

#[tokio::test]
async fn the_disk_info_of_a_drive_that_lost_its_directory_answers_the_missing_disk() {
    let (storage, dir) = open_drive("disk-info-drive-gone", FORMAT);
    let ctx = Ctx::background();

    // Nothing has asked the drive for its DiskInfo yet, so the call measures it now - and the directory
    // the drive was opened on is no longer there.
    std::fs::remove_dir_all(dir.path()).unwrap();
    let error = err_of(storage.disk_info(&ctx, Default::default()).await);
    assert!(is(&error, StorageError::DiskNotFound), "the drive reports the disk it no longer has: {error:#}");
}

// ---------------------------------------------------------------------------------------------
// The rename of a whole directory and the legacy data directory a rename of the old layout makes.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_rename_of_a_directory_onto_a_directory_that_holds_entries_is_refused() {
    let (drive, dir) = open_drive("rename-file-not-empty", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // Neither name ends with a slash, so the drive does not prepare the destination as an empty directory and the
    // rename itself is what the file system answers: a directory that holds entries cannot be replaced.
    std::fs::create_dir_all(dir.child("photos/tree")).unwrap();
    std::fs::write(dir.child("photos/tree/part.1"), b"moved").unwrap();
    std::fs::create_dir_all(dir.child("photos/held")).unwrap();
    std::fs::write(dir.child("photos/held/part.2"), b"already here").unwrap();

    let movement = rename_within("photos", "tree", "held");
    let error = err_of(drive.rename_file(&ctx, &movement).await);
    assert!(is(&error, StorageError::FileAccessDenied), "a directory with content is not a free destination: {error:#}");
    assert!(std::path::Path::new(&dir.child("photos/tree/part.1")).is_file(), "the source keeps what it holds");
    assert!(std::path::Path::new(&dir.child("photos/held/part.2")).is_file(), "the destination keeps what it holds");
}

#[tokio::test]
async fn a_legacy_metadata_that_is_a_link_to_nothing_is_moved_into_place_and_still_names_no_destination() {
    let (drive, dir) = open_drive("dst-meta-legacy-dangling", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    // An object of the old layout whose xl.json is a symbolic link whose target is not there: the drive moves the
    // old name into place without looking at it, and the name it just made still answers that nothing is there.
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::os::unix::fs::symlink("gone", dir.child("photos/obj/xl.json")).unwrap();

    let movement = rename_within("photos", ".tmp/nine", "obj");
    let state = drive.plan_rename(&movement, &inline_upload("photos", ".tmp/nine", VERSION_A, b"hello")).unwrap();
    let buffer = drive.read_dst_meta(&state, true).unwrap();
    assert!(buffer.is_empty(), "the destination holds no metadata the rename could extend");
    assert_eq!(std::fs::read_link(dir.child("photos/obj/xl.meta")).unwrap(), std::path::Path::new("gone"), "the old name was moved into place all the same");
}

#[tokio::test]
async fn a_legacy_rename_that_cannot_make_the_legacy_data_directory_of_the_destination_rolls_the_move_back() {
    let (drive, dir) = open_drive("legacy-mkdir-fail", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    // The state a cleanup of the same key racing this rename leaves: the object directory the drive has just listed
    // is a regular file by the time the legacy data directory below it is made, and the parts it found are still
    // named in the plan.
    std::fs::write(dir.child("photos/obj"), b"not a directory any more").unwrap();
    let movement = rename_within("photos", "obj", "obj");
    let state = rename_state::RenameState {
        mv: &movement,
        src_volume_dir: dir.child("photos"),
        dst_volume_dir: dir.child("photos"),
        src_file_path: dir.child("photos/obj/xl.meta"),
        dst_file_path: dir.child("photos/obj/xl.meta"),
        src_data_path: String::new(),
        dst_data_path: String::new(),
        dst_object_dir: dir.child("photos/obj"),
        dst_buf: Vec::new(),
        skip_parent: String::new(),
        legacy_data_path: dir.child("photos/obj/legacy"),
        legacy_entries: vec!["part.1".to_string()],
        legacy_preserved: true,
        healing: false,
        data_not_inline: false,
        old_data_dir: String::new(),
    };

    let error = err_of(drive.move_legacy_entries(&state).await);
    assert!(is(&error, StorageError::FileAccessDenied), "no legacy data directory can be made below a file: {error:#}");
    assert!(std::path::Path::new(&dir.child("photos/obj")).is_file(), "the roll-back takes away only what the transaction made");
}

// ---------------------------------------------------------------------------------------------
// A destination the drive cannot empty and a trash the drive cannot reach: what a rename and a
// delete answer when the file system refuses the move they were about to make.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_rename_of_a_directory_object_onto_a_directory_that_holds_entries_is_refused_before_anything_moves() {
    let (drive, dir) = open_drive("rename-dir-held", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // Both names end with a slash, so this is the rename of directory objects: the drive prepares the
    // destination first, and a destination that holds entries cannot be emptied entry by entry.
    std::fs::create_dir_all(dir.child("photos/tree")).unwrap();
    std::fs::write(dir.child("photos/tree/part.1"), b"moved").unwrap();
    std::fs::create_dir_all(dir.child("photos/held")).unwrap();
    std::fs::write(dir.child("photos/held/part.2"), b"already here").unwrap();

    let movement = rename_within("photos", "tree/", "held/");
    let error = err_of(drive.rename_file(&ctx, &movement).await);
    assert!(is(&error, StorageError::FileAccessDenied), "a destination that holds entries is not a free destination: {error:#}");
    assert!(holds(&dir, "photos/tree/part.1"), "the source keeps what it holds, nothing of this rename was attempted");
    assert!(holds(&dir, "photos/held/part.2"), "the destination keeps what it holds, the drive removed nothing of it");
}

#[tokio::test]
async fn a_version_delete_that_cannot_move_the_data_directory_of_the_version_to_the_trash_keeps_the_answer_of_the_file_system() {
    let (drive, dir) = open_drive("delete-version-trash-blocked", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // An object with one version whose payload lives in a data directory of its own.
    let version = staged_upload("photos", "obj", VERSION_A, DATA_A);
    drive.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, version.clone()).await.unwrap();
    std::fs::create_dir_all(dir.child(format!("photos/obj/{DATA_A}").as_str())).unwrap();
    std::fs::write(dir.child(format!("photos/obj/{DATA_A}/part.1").as_str()), b"data!").unwrap();

    // The trash of the drive is a plain file by the time the version is removed: the data directory of
    // that version has nowhere to be moved to, and a path the drive cannot reach is refused, not missing.
    std::fs::remove_dir_all(dir.child(".s3lite.sys/tmp")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/tmp"), b"not a directory").unwrap();

    let error = err_of(drive.delete_version(&ctx, delete_req("photos", "obj", version)).await);
    assert!(is(&error, StorageError::FileAccessDenied), "the delete of the version stops at the move it cannot make: {error:#}");
    assert!(holds(&dir, "photos/obj/xl.meta"), "the metadata is not rewritten when the payload of the version could not be moved");
    assert!(holds(&dir, format!("photos/obj/{DATA_A}/part.1").as_str()), "the payload of the version is left exactly where it is");
}

#[tokio::test]
async fn cleaning_an_object_that_cannot_move_a_stray_data_directory_to_the_trash_stops_and_keeps_it() {
    let (drive, dir) = open_drive("clean-trash-blocked", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    // An object holding one inline version and a uuid directory no version of it refers to.
    let meta = meta_with_stale_inline(&drive, b"hello");
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{STRAY_DIR}"))).unwrap();
    std::fs::write(dir.child(&format!("photos/obj/{STRAY_DIR}/part.1")), b"orphan").unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), &meta).unwrap();

    // The trash of the drive is a plain file: the stray directory cannot be moved into it.
    std::fs::remove_dir_all(dir.child(".s3lite.sys/tmp")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/tmp"), b"not a directory").unwrap();

    let error = err_of(drive.clean_abandoned_data(&ctx, "photos", "obj").await);
    assert!(is(&error, StorageError::FileAccessDenied), "the cleaning stops at the stray directory it cannot move: {error:#}");
    assert!(holds(&dir, &format!("photos/obj/{STRAY_DIR}/part.1")), "a stray directory the drive cannot trash stays on the drive");
    assert!(holds(&dir, "photos/obj/xl.meta"), "the metadata of the object is left for the operator, as for every stopped cleaning");
}

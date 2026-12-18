use super::*;

#[test]
fn a_legacy_xl_json_at_the_destination_is_kept_as_a_legacy_version() {
    let drive = unopened_drive();
    let ctx = Ctx::background();
    let legacy = s3lite_types::cmd::XlMetaV1Object {
        version: "1.0.1".to_string(),
        format: "xl".to_string(),
        erasure: s3lite_types::cmd::ErasureInfo { data_blocks: 4, parity_blocks: 2, ..Default::default() },
        data_dir: "an-old-data-dir".to_string(),
        ..Default::default()
    };
    let buf = serde_json::to_vec(&legacy).unwrap();

    let (record, preserved) = drive.parse_dst_meta(&ctx, &buf, "/drive/bucket/obj/xl.json", false).unwrap();
    assert!(preserved, "the data an xl.json describes has to survive the rename");
    let journal = metadata_format(drive.host.xl_meta_settings()).decode(&record).unwrap();
    assert_eq!(journal.versions.len(), 1, "the xl.json becomes one legacy version");
    let kept = &journal.versions[0];
    assert_eq!(kept.listed.kind, s3lite_stored_model::VersionKind::Legacy, "the xl.json becomes a legacy version of the object");
}

#[test]
fn a_legacy_xl_json_that_is_not_a_usable_object_is_dropped() {
    let drive = unopened_drive();
    let ctx = Ctx::background();
    let unusable = s3lite_types::cmd::XlMetaV1Object {
        version: "1.0.1".to_string(),
        format: "xl".to_string(),
        erasure: s3lite_types::cmd::ErasureInfo { data_blocks: 0, parity_blocks: 0, ..Default::default() },
        ..Default::default()
    };
    let buf = serde_json::to_vec(&unusable).unwrap();

    let (record, preserved) = drive.parse_dst_meta(&ctx, &buf, "/drive/bucket/obj/xl.json", false).unwrap();
    assert!(preserved, "the destination still says it was a legacy file");
    assert!(record.is_empty(), "an xl.json without a usable erasure layout adds no version");
}

#[test]
fn the_entries_of_an_object_directory_are_kept_only_when_it_holds_legacy_part_files() {
    let drive = unopened_drive();
    let absent = UnitDir::new("parts-absent");
    let plain = UnitDir::new("parts-plain");
    let parts = UnitDir::new("parts-here");

    assert_eq!(drive.legacy_part_entries(&absent.child("absent")).unwrap(), Vec::<String>::new(), "a directory that is not here holds no legacy part");

    std::fs::write(plain.child("xl.meta"), b"meta").unwrap();
    std::fs::create_dir(plain.child("prefix")).unwrap();
    assert_eq!(drive.legacy_part_entries(&plain.path()).unwrap(), Vec::<String>::new(), "a directory without a part.N file keeps nothing");

    std::fs::write(parts.child("xl.meta"), b"meta").unwrap();
    std::fs::write(parts.child("part.1"), b"x").unwrap();
    let mut entries = drive.legacy_part_entries(&parts.path()).unwrap();
    entries.sort();
    assert_eq!(entries, vec!["part.1".to_string(), "xl.meta".to_string()], "the whole listing is kept once a part.N file is there");

    let error = drive.legacy_part_entries("/parts\0absent").unwrap_err();
    assert!(!is(&error, StorageError::FileNotFound), "a read error that is not a missing directory is reported as it is: {error:#}");
}

#[test]
fn the_parent_below_which_no_directory_has_to_be_made_is_the_volume_for_a_new_object_and_the_object_directory_for_an_overwrite() {
    let movement = RenameMove {
        src: StoragePath::new("bucket", "old/object"),
        dst: StoragePath::new("bucket", "new/object"),
    };
    let mut state = rename_state::RenameState {
        mv: &movement,
        src_volume_dir: "/drive/src-vol".to_string(),
        dst_volume_dir: "/drive/dst-vol".to_string(),
        src_file_path: "/drive/src-vol/old/object/xl.meta".to_string(),
        dst_file_path: "/drive/dst-vol/new/object/xl.meta".to_string(),
        src_data_path: String::new(),
        dst_data_path: String::new(),
        dst_object_dir: String::new(),
        dst_buf: Vec::new(),
        skip_parent: String::new(),
        legacy_data_path: String::new(),
        legacy_entries: Vec::new(),
        legacy_preserved: false,
        healing: false,
        data_not_inline: false,
        old_data_dir: String::new(),
    };

    state.set_dst_buf(Vec::new());
    assert_eq!(state.skip_parent, "/drive/dst-vol", "a new object starts making directories at the volume");

    state.set_dst_buf(b"an existing meta".to_vec());
    assert_eq!(state.skip_parent, "/drive/dst-vol/new/object", "an overwrite starts below the directory of the object it replaces");
    assert_eq!(state.dst_buf, b"an existing meta".to_vec(), "the meta of the destination is kept with it");
}

#[test]
fn the_tree_of_a_directory_goes_away_and_a_path_that_leads_nowhere_is_refused() {
    let drive = unopened_drive();
    let host = &*drive.host;
    let root = UnitDir::new("remove-tree");
    let deep = root.child("a/b/c");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::write(std::path::Path::new(&deep).join("part.1"), b"x").unwrap();
    let file = root.child("a-file");
    std::fs::write(&file, b"x").unwrap();

    assert!(remove_directory_tree(host, &deep).is_ok(), "the tree of the directory is taken away");
    assert!(!std::path::Path::new(&deep).exists(), "nothing of the tree is left behind");

    assert!(remove_directory_tree(host, &root.child("absent")).is_ok(), "a tree that is not there is already gone");

    let error = remove_directory_tree(host, "").unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::typed_errors::RequestError::InvalidArgument), "an empty path names no tree: {error:#}");

    let error = remove_directory_tree(host, "..").unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a path that names the drive itself names no tree: {error:#}");

    let error = remove_directory_tree(host, &format!("{}/{}", root.path(), "x".repeat(256))).unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "a name no file system can hold is refused before the drive is asked: {error:#}");

    let error = remove_directory_tree(host, &format!("{}/child", file)).unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a path below a file leads nowhere, and that is said plainly: {error:#}");
}

#[test]
fn the_directories_a_write_needs_are_made_before_the_file_is_opened() {
    let drive = unopened_drive();
    let host = &*drive.host;
    let root = UnitDir::new("open-all");
    std::fs::write(root.child("a-file"), b"x").unwrap();

    let file = format!("{}/a/b/c/object", root.path());
    let opened = open_file_all(host, &file, libc::O_CREAT | libc::O_WRONLY, false, &root.path()).unwrap();
    drop(opened);
    assert!(std::path::Path::new(&file).exists(), "every directory of the path was made on the way to the file");

    let error = open_file_all(host, &format!("{}/child/xl.meta", root.child("a-file")), libc::O_CREAT | libc::O_WRONLY, false, &root.path()).unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "the parent of the file is a file, so no directory can be made for it: {error:#}");

    let error = make_all_directories(host, "", s3lite_sysio::fsmode::FileMode(0o777), &root.path()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::typed_errors::RequestError::InvalidArgument), "an empty path names no directory: {error:#}");

    let nested = format!("{}/d/e/f", root.path());
    make_all_directories(host, &nested, s3lite_sysio::fsmode::FileMode(0o777), &root.path()).unwrap();
    assert!(std::path::Path::new(&nested).is_dir(), "the directories below the base of the drive are made as needed");

    make_all_directories(host, &root.path(), s3lite_sysio::fsmode::FileMode(0o777), &nested).unwrap();
    assert!(std::path::Path::new(&root.path()).is_dir(), "a base inside the directory asks the drive to make nothing");

    let error = make_all_directories(host, &format!("{}/child", root.child("a-file")), s3lite_sysio::fsmode::FileMode(0o777), &root.path()).unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a directory below a file cannot be made: {error:#}");
}

#[test]
fn a_rename_makes_the_directories_of_its_destination_and_names_what_is_gone() {
    let drive = unopened_drive();
    let host = &*drive.host;
    let root = UnitDir::new("rename-all");
    let source = root.child("source");
    std::fs::write(&source, b"payload").unwrap();

    let destination = format!("{}/deep/nested/level/object", root.path());
    rename_all(host, &source, &destination, &root.path()).unwrap();
    assert!(!std::path::Path::new(&source).exists(), "the source is no longer where it was");
    assert_eq!(std::fs::read(&destination).unwrap(), b"payload", "the destination holds the payload and its directories came with it");

    let error = rename_all(host, "", &destination, &root.path()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::typed_errors::RequestError::InvalidArgument), "a rename without a source renames nothing: {error:#}");

    let error = rename_all(host, &root.child("absent"), &format!("{}/other/object", root.path()), &root.path()).unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "a source that is not here is reported as a missing file: {error:#}");

    let file = root.child("a-file");
    std::fs::write(&file, b"x").unwrap();
    let error = rename_all(host, &file, &format!("{}/child/object", file), &root.path()).unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a destination below a file leads nowhere: {error:#}");
}

#[test]
fn a_globbed_path_without_double_star_lists_the_entries_of_a_directory() {
    let dir = UnitDir::new("glob-plain");
    std::fs::create_dir_all(dir.child("obj/nested")).unwrap();
    std::fs::write(dir.child("obj/xl.meta"), b"x").unwrap();
    std::fs::write(dir.child("obj/nested/part.1"), b"y").unwrap();

    let entries = glob_star(&format!("{}/obj/*", dir.path())).unwrap();
    assert_eq!(entries, vec![dir.child("obj/nested"), dir.child("obj/xl.meta")], "the entries of the directory in lexical order, and nothing below them");
    let deeper = glob_star(&format!("{}/obj/*/*", dir.path())).unwrap();
    assert_eq!(deeper, vec![dir.child("obj/nested/part.1")], "one more level of the pattern reaches the file inside it");

    let error = glob_star(&format!("{}/obj/[a", dir.path())).unwrap_err();
    assert!(error.to_string().starts_with("syntax error in pattern"), "{error:#}");
    assert!(glob_star(&format!("{}/obj/[z-a]", dir.path())).unwrap().is_empty(), "a range no character can match simply answers with nothing");
}

#[test]
fn a_globbed_path_with_double_star_brings_in_the_whole_tree_below_a_match() {
    let dir = UnitDir::new("glob-star");
    std::fs::create_dir_all(dir.child("obj/nested")).unwrap();
    std::fs::write(dir.child("obj/xl.meta"), b"x").unwrap();
    std::fs::write(dir.child("obj/nested/part.1"), b"y").unwrap();
    std::os::unix::fs::symlink(dir.child("obj"), dir.child("link")).unwrap();

    let tree = glob_star(&format!("{}/obj/**", dir.path())).unwrap();
    assert_eq!(tree, vec![dir.child("obj"), dir.child("obj/nested"), dir.child("obj/nested/part.1"), dir.child("obj/xl.meta")], "the matched directory itself, then everything below it in lexical order");

    let link = glob_star(&format!("{}/link/**", dir.path())).unwrap();
    assert_eq!(link, vec![dir.child("link")], "a symbolic link is named but never followed");

    let every = glob_star(&format!("{}/*/**", dir.path())).unwrap();
    assert_eq!(every, vec![dir.child("link"), dir.child("obj"), dir.child("obj/nested"), dir.child("obj/nested/part.1"), dir.child("obj/xl.meta")], "each entry brings in its own tree, and a link brings in only itself");

    // The part of the pattern that follows `**` is globbed once per match: a broken pattern there
    // is reported the same way as a broken pattern before it.
    let broken = glob_star(&format!("{}/obj/**/[a", dir.path())).unwrap_err();
    assert!(broken.to_string().starts_with("syntax error in pattern"), "{broken:#}");
}

#[test]
fn a_drive_whose_directory_cannot_be_reached_is_gone_rather_than_unformatted() {
    let drive = unopened_drive();

    // Reading format.json said "no such file", and the drive itself cannot be reached either.
    let error = drive.format_file_err(errno(libc::ENOENT));
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");
}

#[test]
fn an_unexpected_error_of_the_format_read_says_the_backend_is_corrupted() {
    let drive = unopened_drive();

    // Neither a missing file nor a refused access: the drive is there, its backend is not trustworthy.
    let error = drive.format_file_err(errno(libc::EIO));
    assert!(is(&error, StorageError::CorruptedBackend), "{error:#}");
}

#[tokio::test]
async fn a_drive_reads_its_disk_id_from_format_json_and_remembers_it() {
    let (storage, dir) = open_unformatted_drive("disk-id");
    assert!(is(&storage.get_disk_id().unwrap_err(), StorageError::UnformattedDisk), "a drive without format.json knows no ID");

    // The drive is formatted while it is open: the next call reads the file and remembers what it says.
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), FORMAT).unwrap();
    assert_eq!(storage.get_disk_id().unwrap(), DISK_ID);
    {
        let state = storage.r_lock();
        assert_eq!(state.disk_id, DISK_ID, "the ID of the drive is the disk it names in its own set");
        assert_eq!(state.format_data, FORMAT.as_bytes(), "the bytes of format.json are kept as they were read");
        assert!(!state.format_legacy, "SIPMOD+PARITY is not a legacy layout");
        assert!(state.format_file_info.is_some(), "the drive remembers the file it read");
    }

    // A fresh ID is answered from the state without touching the drive again.
    assert_eq!(storage.get_disk_id().unwrap(), DISK_ID);

    // An ID older than a second is checked again: the same unchanged file keeps the same ID, and the
    // check is stamped so that the next call is cheap again.
    {
        let mut state = storage.lock_exclusive();
        state.format_last_check = s3lite_time::Timestamp::default();
    }
    assert_eq!(storage.get_disk_id().unwrap(), DISK_ID, "an unchanged format.json changes nothing");
    assert_ne!(storage.r_lock().format_last_check, s3lite_time::Timestamp::default(), "the fresh check is stamped again");
}

#[tokio::test]
async fn a_drive_whose_format_json_is_an_empty_file_is_corrupted_not_unformatted() {
    let (opened, _dir) = try_open_drive("empty-format", Some(""), ConfigHost::new(), ".s3lite.sys");
    let storage = opened.unwrap();

    // The drive opened: an empty format.json names no disk, but the file itself was seen.
    assert_eq!(storage.r_lock().disk_id, "", "an empty format.json names no disk");
    assert!(storage.r_lock().format_file_info.is_some(), "the drive did see the file");

    let error = storage.get_disk_id().unwrap_err();
    assert!(is(&error, StorageError::CorruptedFormat), "an empty format.json is a broken format, not a missing one: {error:#}");
}

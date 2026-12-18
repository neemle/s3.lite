use super::*;

#[test]
fn reading_the_drive_format_reports_a_permission_error_as_disk_access_denied() {
    let drive = unopened_drive();

    let error = drive.format_file_err(errno(libc::EACCES));

    assert!(is(&error, StorageError::DiskAccessDenied), "{error:#}");
}

#[test]
fn map_os_error_tells_refused_access_failing_drives_and_exhausted_descriptors() {
    assert_mapping(
        "map_os_error",
        |err| map_os_error(err, StorageError::VolumeAccessDenied),
        &[
            (libc::EACCES, Some(StorageError::VolumeAccessDenied)),
            (libc::EPERM, Some(StorageError::VolumeAccessDenied)),
            (libc::EROFS, Some(StorageError::VolumeAccessDenied)),
            (libc::EIO, Some(StorageError::FaultyDisk)),
            (libc::EMFILE, Some(StorageError::TooManyOpenFiles)),
            (libc::ENFILE, Some(StorageError::TooManyOpenFiles)),
            (libc::ENOSPC, None),
        ],
    );
}

#[test]
fn convert_access_error_tells_a_missing_volume_before_anything_else() {
    assert_mapping(
        "convert_access_error",
        |err| convert_access_error(err, StorageError::FileAccessDenied),
        &[
            (libc::ENOENT, Some(StorageError::VolumeNotFound)),
            (libc::EACCES, Some(StorageError::FileAccessDenied)),
            (libc::EIO, Some(StorageError::FaultyDisk)),
            (libc::ENOTDIR, None),
        ],
    );
}

#[test]
fn opening_a_file_for_writing_maps_the_errors_of_the_path_and_of_the_drive() {
    assert_mapping(
        "write_open_error",
        write_open_error,
        &[
            (libc::EISDIR, Some(StorageError::IsNotRegular)),
            (libc::ENOTDIR, Some(StorageError::FileAccessDenied)),
            (libc::EACCES, Some(StorageError::FileAccessDenied)),
            (libc::EIO, Some(StorageError::FaultyDisk)),
            (libc::EMFILE, Some(StorageError::TooManyOpenFiles)),
            (libc::ENOENT, None),
        ],
    );
}

#[test]
fn opening_a_file_for_direct_writing_maps_what_a_probe_of_the_drive_can_meet() {
    assert_mapping(
        "direct_open_error",
        direct_open_error,
        &[
            (libc::EINVAL, Some(StorageError::UnsupportedDisk)),
            (libc::ENOTDIR, Some(StorageError::DiskNotDir)),
            (libc::ENOENT, Some(StorageError::DiskNotFound)),
            (libc::EACCES, Some(StorageError::DiskAccessDenied)),
            (libc::EIO, Some(StorageError::FaultyDisk)),
            (libc::ENOSPC, None),
        ],
    );
}

#[test]
fn opening_a_file_for_reading_maps_missing_files_and_refused_access() {
    assert_mapping(
        "read_file_open_error",
        read_file_open_error,
        &[
            (libc::ENOENT, Some(StorageError::FileNotFound)),
            (libc::ENOTDIR, Some(StorageError::FileAccessDenied)),
            (libc::EACCES, Some(StorageError::FileAccessDenied)),
            (libc::EIO, Some(StorageError::FaultyDisk)),
            (libc::EMFILE, Some(StorageError::TooManyOpenFiles)),
            (libc::ENOSPC, None),
        ],
    );
}

#[test]
fn reading_the_format_file_at_open_tells_a_missing_one_from_a_refused_or_failing_drive() {
    let outcome = |code: i32| format_migrate_err(errno(code));
    assert!(outcome(libc::ENOENT).is_ok(), "no format.json is an unformatted drive, not an error");
    assert!(is(&outcome(libc::EACCES).unwrap_err(), StorageError::DiskAccessDenied));
    assert!(is(&outcome(libc::EIO).unwrap_err(), StorageError::FaultyDisk));
    assert_eq!(carried_errno(&outcome(libc::ENOSPC).unwrap_err()), Some(libc::ENOSPC));
}

#[test]
fn the_disk_info_of_a_drive_maps_a_missing_path_a_long_name_and_a_failing_drive() {
    assert_mapping(
        "disk_info_err",
        disk_info_err,
        &[
            (libc::ENOENT, Some(StorageError::DiskNotFound)),
            (libc::ENAMETOOLONG, Some(StorageError::FileNameTooLong)),
            (libc::EIO, Some(StorageError::FaultyDisk)),
            (libc::EACCES, None),
        ],
    );
}

#[test]
fn listing_the_volumes_maps_the_access_and_the_missing_drive() {
    let access: Error = StorageError::FileAccessDenied.into();
    let missing: Error = StorageError::FileNotFound.into();
    let other: Error = StorageError::FaultyDisk.into();
    assert!(is(&list_vols_err(access), StorageError::DiskAccessDenied));
    assert!(is(&list_vols_err(missing), StorageError::DiskNotFound));
    assert!(is(&list_vols_err(other), StorageError::FaultyDisk));
}

#[test]
fn renaming_a_legacy_metadata_file_maps_the_errors_of_the_rename() {
    let map = |err: Error| rename_legacy_err(err, "from", "to");
    assert!(is(&map(errno(libc::ENOTDIR)), StorageError::FileNotFound));
    assert!(is(&map(errno(libc::ENOENT)), StorageError::FileNotFound));
    let cross_device = map(errno(libc::EXDEV)).to_string();
    assert!(cross_device.contains(&StorageError::CrossDeviceLink.to_string()), "{cross_device}");
    assert!(cross_device.contains("(from)->(to)"), "a cross device rename names both paths: {cross_device}");
    assert_eq!(carried_errno(&map(errno(libc::ENOSPC))), Some(libc::ENOSPC));
}

#[test]
fn renaming_a_part_maps_a_missing_or_refused_source_to_the_unknown_upload_id() {
    assert!(is(&rename_part_error(errno(libc::ENOTEMPTY)), StorageError::FileAccessDenied));
    assert!(is(&rename_part_error(errno(libc::ENOTDIR)), StorageError::FileAccessDenied));
    for code in [libc::ENOENT, libc::EACCES] {
        assert!(s3lite_errkit::has(&rename_part_error(errno(code)), &PeerError::UploadIDNotFound), "errno {code}");
    }
    assert!(is(&rename_part_error(errno(libc::ENOSPC)), StorageError::DiskFull));
}

#[test]
fn deleting_a_file_ignores_what_is_gone_and_maps_the_rest() {
    let outcome = |code: i32, path: &str| delete_file_error(errno(code), path);
    assert!(outcome(libc::ENOTEMPTY, "dir").is_ok(), "a directory with content is left alone");
    assert!(is(&outcome(libc::ENOTEMPTY, "prefix/").unwrap_err(), StorageError::FileNotFound), "an empty prefix is told");
    assert!(outcome(libc::ENOENT, "gone").is_ok());
    let typed_missing: Error = StorageError::FileNotFound.into();
    assert!(delete_file_error(typed_missing, "gone").is_ok());
    assert!(is(&outcome(libc::EACCES, "file").unwrap_err(), StorageError::FileAccessDenied));
    assert!(is(&outcome(libc::EIO, "file").unwrap_err(), StorageError::FaultyDisk));
    assert_eq!(carried_errno(&outcome(libc::ENOSPC, "file").unwrap_err()), Some(libc::ENOSPC));
}

#[test]
fn a_drive_is_almost_filled_when_the_free_space_or_the_free_inodes_are_a_few_percent_of_the_used_ones() {
    let info = |free: u64, used: u64, free_inodes: u64, used_inodes: u64| DiskInfo { free, used, free_inodes, used_inodes, ..Default::default() };
    assert!(!almost_filled(&info(0, 0, 0, 100)), "a drive that holds nothing has room");
    assert!(!almost_filled(&info(1, 100, 0, 0)), "and one without inode counts is not judged by them");
    assert!(!almost_filled(&info(50, 100, 50, 100)));
    assert!(almost_filled(&info(4, 100, 50, 100)), "4% of the used space is free");
    assert!(almost_filled(&info(50, 100, 4, 100)), "4% of the used inodes are free");
}

#[test]
fn strict_unit_empty_metadata_maps_to_object_or_version_not_found() {
    let mut info = FileInfo::default();
    let error = version_not_found_err(&info);
    assert!(is(&error, StorageError::FileNotFound), "an unspecified version maps to the object error");

    info.version_id = "version-7".to_string();
    let error = version_not_found_err(&info);
    assert!(is(&error, StorageError::FileVersionNotFound), "an explicit version maps to the version error");
}

#[test]
fn strict_unit_written_size_checks_exact_short_long_and_unbounded_writes() {
    let target = DirectWrite { file_path: "part.1", file_size: 8, flags: 0, skip_parent: "" };
    assert!(check_written(8, &target).is_ok());
    assert!(is(&check_written(7, &target).unwrap_err(), StorageError::LessData));
    assert!(is(&check_written(9, &target).unwrap_err(), StorageError::MoreData));

    let unbounded = DirectWrite { file_size: -1, ..target };
    assert!(check_written(0, &unbounded).is_ok());
}

#[test]
fn strict_unit_format_file_parser_reads_layout_and_types_malformed_json() {
    let bytes = br#"{"xl":{"this":"disk-a","sets":[["disk-a","disk-b"]],"distributionAlgo":"CRCMOD"}}"#;
    let parsed = parse_format_file(bytes).unwrap();
    assert_eq!(parsed.this.0, "disk-a");
    let ids: Vec<Vec<&str>> = parsed.sets.iter().map(|set| set.iter().map(|id| id.0.as_str()).collect()).collect();
    assert_eq!(ids, vec![vec!["disk-a", "disk-b"]]);
    assert!(crate::cmd::xl_storage::err_error::legacy_layout(&parsed));

    let error = parse_format_file(b"{").unwrap_err();
    assert!(is(&error, StorageError::CorruptedFormat), "{error:#}");
}

#[test]
fn strict_unit_data_paths_keep_local_layout_and_omit_remote_or_missing_data() {
    let movement = RenameMove {
        src: StoragePath::new("bucket", "old/object"),
        dst: StoragePath::new("bucket", "new/object"),
    };
    let local = FileInfo { data_dir: "data-1".to_string(), ..Default::default() };
    assert_eq!(
        data_paths(&local, "source-volume", "destination-volume", &movement),
        ("source-volume/old/object/data-1/".to_string(), "destination-volume/new/object/data-1".to_string())
    );

    let remote = FileInfo { data_dir: "data-2".to_string(), transition_status: "complete".to_string(), ..Default::default() };
    assert_eq!(data_paths(&remote, "source-volume", "destination-volume", &movement), (String::new(), String::new()));
    assert_eq!(data_paths(&FileInfo::default(), "source-volume", "destination-volume", &movement), (String::new(), String::new()));
}

#[test]
fn strict_unit_context_error_preserves_deadline_and_defaults_live_context_to_canceled() {
    let live = s3lite_ctx::Ctx::background();
    assert_eq!(ctx_canceled_err(&live).to_string(), "context canceled");

    let expired = live.with_timeout(std::time::Duration::ZERO);
    assert_eq!(ctx_canceled_err(&expired).to_string(), "context deadline exceeded");
}

#[test]
fn strict_unit_replace_version_data_keeps_shared_and_healing_data() {
    const FIRST: &str = "11111111-1111-4111-8111-111111111111";
    const SECOND: &str = "33333333-3333-4333-8333-333333333333";
    const DATA_DIR: &str = "22222222-2222-4222-8222-222222222222";
    let settings = unopened_drive().host.xl_meta_settings();
    let held = |versions: &[FileInfo], inline: &[(&str, &[u8])]| {
        let mut meta = XlMetaV2::with_settings(settings);
        for version in versions {
            meta.add_version(version.clone()).unwrap();
        }
        for (key, payload) in inline {
            meta.data.replace(key, payload);
        }
        crate::cmd::xl_storage::error_glob::marshal_xl_meta(&meta)
    };
    let inline_of = |record: &[u8], key: &str| {
        let journal = metadata_format(settings).decode(record).unwrap();
        journal.inline.iter().find(|item| item.key == key.as_bytes()).map(|item| item.shard.clone())
    };

    let missing = held(&[], &[("preserved", b"payload".as_slice())]);
    let mut missing_response = RenameDataResp::default();
    let (renamed, _) = add_renamed_version(settings, &missing, &strict_unit_version(FIRST, DATA_DIR, 1_000), false, &mut missing_response).unwrap();
    assert!(missing_response.old_data_dir.is_empty());
    assert_eq!(inline_of(&renamed, "preserved").as_deref(), Some(b"payload".as_slice()));

    let shared = held(&[strict_unit_version(FIRST, DATA_DIR, 1_000), strict_unit_version(SECOND, DATA_DIR, 2_000)], &[]);
    let mut shared_response = RenameDataResp::default();
    add_renamed_version(settings, &shared, &strict_unit_version(FIRST, DATA_DIR, 3_000), false, &mut shared_response).unwrap();
    assert!(shared_response.old_data_dir.is_empty(), "a live version still references the directory");

    let unshared = held(
        &[strict_unit_version(FIRST, DATA_DIR, 1_000)],
        &[(FIRST, b"inline payload".as_slice()), (DATA_DIR, b"directory marker".as_slice())],
    );
    let mut response = RenameDataResp::default();
    let replacing = strict_unit_version(FIRST, SECOND, 3_000);
    let (renamed, _) = add_renamed_version(settings, &unshared, &replacing, false, &mut response).unwrap();
    assert_eq!(response.old_data_dir, DATA_DIR);
    assert!(inline_of(&renamed, FIRST).is_none());
    assert!(inline_of(&renamed, DATA_DIR).is_none());

    let mut healing_response = RenameDataResp::default();
    let (renamed, _) = add_renamed_version(settings, &unshared, &replacing, true, &mut healing_response).unwrap();
    assert!(healing_response.old_data_dir.is_empty());
    assert_eq!(inline_of(&renamed, FIRST).as_deref(), Some(b"inline payload".as_slice()));
    assert_eq!(inline_of(&renamed, DATA_DIR).as_deref(), Some(b"directory marker".as_slice()));
}

#[test]
fn strict_unit_legacy_rename_maps_a_kind_not_raw_errno_not_found() {
    let error: Error = std::io::Error::new(std::io::ErrorKind::NotFound, "missing source").into();
    assert!(is(&rename_legacy_err(error, "old", "new"), StorageError::FileNotFound));
}

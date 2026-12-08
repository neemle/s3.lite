//! The mapping of OS errors to storage errors. A drive cannot be made to fail with an I/O error, a refused access (the
//! tests run as root) or an exhausted descriptor table, so these cases are pinned on errors built from the errno.







use crate::cmd::xl_storage::error_glob::rename_part_error;
use crate::cmd::xl_storage::error_glob::glob_star;
use crate::cmd::xl_storage::err_error::delete_file_error;
use crate::cmd::xl_storage::err_error::write_open_error;
use crate::cmd::xl_storage::err_error::read_file_open_error;
use crate::cmd::xl_storage::err_error::direct_open_error;
use crate::cmd::xl_storage::err_error::rename_legacy_err;
use crate::cmd::xl_storage::err_error::almost_filled;
use crate::cmd::xl_storage::err_error::list_vols_err;
use crate::cmd::xl_storage::format_xl::format_migrate_err;
use crate::cmd::xl_storage::err_error::disk_info_err;
use crate::cmd::xl_storage::err_error::version_not_found_err;
use crate::cmd::xl_storage::err_error::{check_written, data_paths, parse_format_file};
use crate::cmd::xl_storage::err_error::replace_version_data;
use crate::cmd::xl_storage::err_error::ctx_canceled_err;
use crate::cmd::xl_storage::DirectWrite;
use s3lite_ports::ports::storage::{RenameMove, StoragePath};
use super::super::*;
use crate::prelude::Error;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::{new_file_info, ObjectPartInfo, RenameDataResp, XlMetaV2};
use std::sync::Arc;
use super::*;

mod damaged_inline;
mod failing_reads;
mod os_faults;
mod refused_access;
mod ranges;

fn errno(code: i32) -> Error {
    std::io::Error::from_raw_os_error(code).into()
}

fn is(err: &Error, want: StorageError) -> bool {
    s3lite_errkit::has(err, &want)
}

/// The error of a call whose answer is not `Debug` (the plan of a rename borrows the rename itself).
fn err_of<T, E>(result: Result<T, E>) -> E {
    match result {
        Ok(_) => panic!("the call was expected to fail"),
        Err(error) => error,
    }
}

#[test]
fn reading_the_drive_format_reports_a_permission_error_as_disk_access_denied() {
    let drive = unopened_drive();

    let error = drive.format_file_err(errno(libc::EACCES));

    assert!(is(&error, StorageError::DiskAccessDenied), "{error:#}");
}

/// The errno an error carries, for the errors that pass through unchanged.
fn carried_errno(err: &Error) -> Option<i32> {
    s3lite_errkit::find::<_, std::io::Error>(err).and_then(std::io::Error::raw_os_error)
}

/// A mapping from an OS error to what the drive reports, as a table: (errno, the storage error, None when the error
/// passes through unchanged).
fn assert_mapping(name: &str, map: impl Fn(Error) -> Error, table: &[(i32, Option<StorageError>)]) {
    for (code, want) in table {
        let got = map(errno(*code));
        match want {
            Some(want) => assert!(is(&got, want.clone()), "{name}: errno {code} gave {got:#}, wanted {want:?}"),
            None => assert_eq!(carried_errno(&got), Some(*code), "{name}: errno {code} must pass through, got {got:#}"),
        }
    }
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
    assert_eq!(parsed.erasure.this, "disk-a");
    assert_eq!(parsed.erasure.sets, vec![vec!["disk-a", "disk-b"]]);
    assert!(parsed.legacy());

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

fn strict_unit_version(version_id: &str, data_dir: &str, seconds: i64) -> FileInfo {
    let mut info = new_file_info("object", 2, 2);
    info.volume = "bucket".to_string();
    info.name = "object".to_string();
    info.version_id = version_id.to_string();
    info.data_dir = data_dir.to_string();
    info.mod_time = s3lite_time::Timestamp::from_secs_nanos(seconds, 0);
    info.size = 10;
    info.erasure.index = 1;
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: 10,
        actual_size: 10,
        mod_time: info.mod_time,
        ..Default::default()
    }];
    info
}

#[test]
fn strict_unit_replace_version_data_keeps_shared_and_healing_data() {
    const FIRST: &str = "11111111-1111-4111-8111-111111111111";
    const SECOND: &str = "33333333-3333-4333-8333-333333333333";
    const DATA_DIR: &str = "22222222-2222-4222-8222-222222222222";

    let mut missing = XlMetaV2::default();
    missing.data.replace("preserved", b"payload");
    let mut missing_response = RenameDataResp::default();
    replace_version_data(&mut missing, FIRST, false, &mut missing_response);
    assert!(missing_response.old_data_dir.is_empty());
    assert_eq!(missing.data.find("preserved"), Some(b"payload".as_slice()));

    let mut shared = XlMetaV2::default();
    shared.add_version(strict_unit_version(FIRST, DATA_DIR, 1_000)).unwrap();
    shared.add_version(strict_unit_version(SECOND, DATA_DIR, 2_000)).unwrap();
    assert_eq!(shared.shared_data_dir_count_str(FIRST, DATA_DIR), 1);
    let mut shared_response = RenameDataResp::default();
    replace_version_data(&mut shared, FIRST, false, &mut shared_response);
    assert!(shared_response.old_data_dir.is_empty(), "a live version still references the directory");

    let mut unshared = XlMetaV2::default();
    unshared.add_version(strict_unit_version(FIRST, DATA_DIR, 1_000)).unwrap();
    unshared.data.replace(FIRST, b"inline payload");
    unshared.data.replace(DATA_DIR, b"directory marker");
    let mut response = RenameDataResp::default();
    replace_version_data(&mut unshared, FIRST, false, &mut response);
    assert_eq!(response.old_data_dir, DATA_DIR);
    assert!(unshared.data.find(FIRST).is_none());
    assert!(unshared.data.find(DATA_DIR).is_none());

    let mut healing = XlMetaV2::default();
    healing.add_version(strict_unit_version(FIRST, DATA_DIR, 1_000)).unwrap();
    healing.data.replace(FIRST, b"inline payload");
    healing.data.replace(DATA_DIR, b"directory marker");
    let mut healing_response = RenameDataResp::default();
    replace_version_data(&mut healing, FIRST, true, &mut healing_response);
    assert!(healing_response.old_data_dir.is_empty());
    assert_eq!(healing.data.find(FIRST), Some(b"inline payload".as_slice()));
    assert_eq!(healing.data.find(DATA_DIR), Some(b"directory marker".as_slice()));
}

#[test]
fn strict_unit_legacy_rename_maps_a_kind_not_raw_errno_not_found() {
    let error: Error = std::io::Error::new(std::io::ErrorKind::NotFound, "missing source").into();
    assert!(is(&rename_legacy_err(error, "old", "new"), StorageError::FileNotFound));
}

#[test]
fn strict_unit_disk_format_uses_the_first_matching_position_in_the_recorded_layout() {
    use crate::format_identity::disk_format_index_of;

    let format = parse_format_file(br#"{
        "version":"1", "format":"xl",
        "xl":{"version":"3", "this":"disk-d", "distributionAlgo":"SIPMOD+PARITY",
              "sets":[["disk-a","disk-b"],["disk-c","disk-d"],["disk-d"]]}
    }"#).unwrap();

    assert!(!format.legacy());
    assert_eq!(disk_format_index_of(&format, &format.erasure.this).unwrap(), (1, 1));
    assert_eq!(disk_format_index_of(&format, "disk-a").unwrap(), (0, 0));
    let absent = disk_format_index_of(&format, "disk-z").unwrap_err();
    assert_eq!(absent.to_string(), "DriveID: disk-z not found");
}

#[test]
fn strict_unit_disk_format_rejects_empty_offline_and_out_of_layout_drive_ids() {
    use crate::format_identity::{disk_format_index_of, DiskFormat, OFFLINE_DISK_UUID};

    let format = parse_format_file(br#"{"xl":{"sets":[["disk-a"],["disk-b","extra"]]}}"#).unwrap();
    let empty = disk_format_index_of(&format, "").unwrap_err();
    assert!(is(&empty, StorageError::DiskNotFound));
    let offline = disk_format_index_of(&format, OFFLINE_DISK_UUID).unwrap_err();
    assert_eq!(offline.to_string(), format!("DriveID: {OFFLINE_DISK_UUID} is offline"));
    assert_eq!(disk_format_index_of(&format, "disk-b").unwrap(), (1, 0));
    assert_eq!(disk_format_index_of(&format, "extra").unwrap_err().to_string(), "DriveID: extra not found");
    let without_layout = parse_format_file(br#"{"version":"1","format":"xl"}"#).unwrap();
    assert_eq!(without_layout, DiskFormat::default());
    assert_eq!(disk_format_index_of(&without_layout, "disk-a").unwrap_err().to_string(), "DriveID: disk-a not found");
}

#[test]
fn strict_unit_storage_path_guards_enforce_component_length_and_reject_single_dot_paths() {
    use crate::cmd::xl_storage::format_xl::{check_path_length, is_valid_volname};

    for path in [".", "..", "/"] {
        assert!(is(&check_path_length(path).unwrap_err(), StorageError::FileAccessDenied), "{path}");
    }
    let at_limit = "é".repeat(255);
    assert!(check_path_length(&format!("{at_limit}/{at_limit}")).is_ok());
    let too_long = format!("bucket/{at_limit}x/object");
    assert!(is(&check_path_length(&too_long).unwrap_err(), StorageError::FileNameTooLong));
    assert!(!is_valid_volname("ab"));
    assert!(is_valid_volname("abc"));
}

#[test]
fn strict_unit_empty_drive_path_is_rejected_before_resolving_it() {
    use crate::cmd::xl_storage::format_xl::get_valid_path;
    use s3lite_types::domain::types::typed_errors::RequestError;

    let host = PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() };
    let error = get_valid_path(&host, "").unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
}

#[test]
fn a_relative_drive_path_is_resolved_against_the_working_directory_and_refused_when_that_cannot_be_read() {
    use crate::cmd::xl_storage::format_xl::get_valid_path_in;

    let host = PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() };
    let dir = UnitDir::new("relative-drive");
    std::fs::create_dir(dir.child("drive")).unwrap();

    let working = std::path::PathBuf::from(dir.path());
    let resolved = get_valid_path_in(&host, "drive", &mut || Ok(working.clone())).unwrap();
    assert_eq!(resolved, dir.child("drive"), "a relative path is made absolute below the working directory");

    let error = get_valid_path_in(&host, "drive", &mut || Err(std::io::Error::from_raw_os_error(libc::ENOENT))).unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOENT), "a working directory that cannot be read leaves a relative path unresolved, and nothing is made: {error:#}");

    let mut asked = false;
    let absolute = get_valid_path_in(&host, &dir.path(), &mut || { asked = true; Err(std::io::Error::from_raw_os_error(libc::ENOENT)) }).unwrap();
    assert_eq!(absolute, dir.path(), "an absolute path is taken as it is");
    assert!(!asked, "and the working directory is not even asked for");
}

#[test]
fn strict_unit_inline_cleanup_finds_only_unreferenced_keys_and_surfaces_invalid_format() {
    use crate::cmd::xl_storage::error_glob::{abandoned_base_dir, stale_inline_entries};
    use s3lite_types::cmd::XlMetaInlineData;

    let mut meta = XlMetaV2::default();
    assert!(stale_inline_entries(&meta, &[]).unwrap().is_empty());
    for key in ["referenced", "stale-a", "stale-b"] {
        meta.data.replace(key, key.as_bytes());
    }
    let wanted = ["referenced".to_owned(), "absent".to_owned(), "referenced".to_owned()];
    let mut stale = stale_inline_entries(&meta, &wanted).unwrap();
    stale.sort();
    assert_eq!(stale, ["stale-a", "stale-b"]);
    assert_eq!(meta.data.find("stale-a"), Some(b"stale-a".as_slice()));
    assert_eq!(abandoned_base_dir("/drive/bucket", "prefix/object"), "/drive/bucket/prefix/object/");

    meta.data = XlMetaInlineData(vec![0xff, 0x80]);
    let error = stale_inline_entries(&meta, &wanted).unwrap_err();
    assert_eq!(error.to_string(), "xlMetaInlineData: unknown version");
}

#[test]
fn strict_unit_metadata_removal_ignores_missing_objects_and_propagates_missing_restore_expiry() {
    const VERSION: &str = "11111111-1111-4111-8111-111111111111";
    const DATA_DIR: &str = "22222222-2222-4222-8222-222222222222";
    let mut meta = XlMetaV2::default();
    let version = strict_unit_version(VERSION, DATA_DIR, 1_000);
    assert_eq!(XlStorage::remove_version_from_meta(&mut meta, &version).unwrap(), None);

    let mut expiry = version.clone();
    expiry.expire_restored = true;
    expiry.deleted = true;
    let error = XlStorage::remove_version_from_meta(&mut meta, &expiry).unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound));
    assert!(meta.versions.is_empty());

    meta.add_version(version.clone()).unwrap();
    assert_eq!(XlStorage::remove_version_from_meta(&mut meta, &version).unwrap().as_deref(), Some(DATA_DIR));
    assert!(meta.versions.is_empty());
}

#[test]
fn strict_unit_inline_removal_clears_version_and_legacy_directory_keys() {
    use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

    let mut meta = XlMetaV2::default();
    for key in [NULL_VERSION_ID, "explicit-version", "null-dir", "explicit-dir", "unrelated"] {
        meta.data.replace(key, key.as_bytes());
    }
    XlStorage::drop_inline_data(&mut meta, &FileInfo::default(), "null-dir");
    assert!(meta.data.find(NULL_VERSION_ID).is_none());
    assert!(meta.data.find("null-dir").is_none());
    assert_eq!(meta.data.find("explicit-dir"), Some(b"explicit-dir".as_slice()));

    let explicit = FileInfo { version_id: "explicit-version".to_owned(), ..Default::default() };
    XlStorage::drop_inline_data(&mut meta, &explicit, "explicit-dir");
    assert!(meta.data.find("explicit-version").is_none());
    assert!(meta.data.find("explicit-dir").is_none());
    assert_eq!(meta.data.find("unrelated"), Some(b"unrelated".as_slice()));
}

#[test]
fn strict_unit_renamed_null_version_tracks_old_tier_content_only_for_an_overwrite() {
    use crate::cmd::xl_storage::error_glob::add_renamed_version;
    use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

    const OLD_DIR: &str = "22222222-2222-4222-8222-222222222222";
    const NEW_DIR: &str = "33333333-3333-4333-8333-333333333333";
    const FREE_VERSION: &str = "44444444-4444-4444-8444-444444444444";
    const EXPLICIT: &str = "55555555-5555-4555-8555-555555555555";
    let mut old = strict_unit_version("", OLD_DIR, 1_000);
    old.transition_status = "complete".to_owned();
    old.transition_tier = "COLD".to_owned();
    old.transitioned_obj_name = "remote/object".to_owned();
    old.transition_version_id = "remote-version".to_owned();
    let mut base = XlMetaV2::default();
    base.add_version(old).unwrap();

    let mut replacement = strict_unit_version("", NEW_DIR, 2_000);
    replacement.set_tier_free_version_id(FREE_VERSION);
    let mut overwritten = base.clone();
    add_renamed_version(&mut overwritten, &replacement, false, &mut RenameDataResp::default()).unwrap();
    let (_, current) = overwritten.find_version_str(NULL_VERSION_ID).unwrap();
    assert_eq!(current.get_data_dir(), NEW_DIR);
    let (_, marker) = overwritten.find_version_str(FREE_VERSION).unwrap();
    let marker_info = marker.to_file_info("bucket", "object", false).unwrap();
    assert!(marker_info.tier_free_version());
    assert_eq!(marker_info.transition_tier, "COLD");
    assert_eq!(marker_info.transitioned_obj_name, "remote/object");
    assert_eq!(marker_info.transition_version_id, "remote-version");

    let mut restored = base.clone();
    let mut restore = replacement.clone();
    restore.metadata.insert(
        "x-amz-restore".to_owned(),
        r#"ongoing-request="false", expiry-date="Wed, 01 Jan 2031 00:00:00 GMT""#.to_owned(),
    );
    assert!(restore.is_restore_obj_req());
    add_renamed_version(&mut restored, &restore, false, &mut RenameDataResp::default()).unwrap();
    assert!(is(&restored.find_version_str(FREE_VERSION).unwrap_err(), StorageError::FileVersionNotFound));

    let mut healed = base.clone();
    let mut heal = replacement.clone();
    heal.set_healing();
    let mut response = RenameDataResp::default();
    add_renamed_version(&mut healed, &heal, true, &mut response).unwrap();
    assert!(response.old_data_dir.is_empty());
    assert!(is(&healed.find_version_str(FREE_VERSION).unwrap_err(), StorageError::FileVersionNotFound));

    replacement.version_id = EXPLICIT.to_owned();
    add_renamed_version(&mut base, &replacement, false, &mut RenameDataResp::default()).unwrap();
    assert_eq!(base.find_version_str(EXPLICIT).unwrap().1.get_data_dir(), NEW_DIR);
    assert_eq!(base.find_version_str(NULL_VERSION_ID).unwrap().1.get_data_dir(), OLD_DIR);
    assert!(is(&base.find_version_str(FREE_VERSION).unwrap_err(), StorageError::FileVersionNotFound));
}

struct PlainHost {
    bus: crate::host::TraceBus,
    os: OsMetrics,
}

impl XlStorageHost for PlainHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
}

fn unopened_drive() -> XlStorage {
    let host = Arc::new(PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() });
    let endpoint = new_endpoint("/drive").unwrap();
    format_xl::new_xl_storage_unset(&endpoint, host, SysDirs::new(".s3lite.sys").unwrap(), Ctx::background().child())
}

#[test]
fn the_direct_io_probe_is_skipped_on_the_file_system_that_is_known_to_support_it() {
    let storage = unopened_drive();

    storage.check_o_direct_disk_support("XFS").unwrap();
    assert!(storage.host.os_metrics().report().life_time_ops.is_none(), "the probe issued no OS calls");
}

#[tokio::test]
async fn trash_cleanup_can_stop_while_the_drive_has_no_pending_purges() {
    let storage = unopened_drive();
    let shutdown = storage.immediate_purge_cancel.clone();
    let cleanup = storage.cleanup_trash_immediate_callers(&shutdown);
    let cancel = async {
        tokio::task::yield_now().await;
        shutdown.cancel();
    };

    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        tokio::join!(cleanup, cancel);
    }).await.unwrap();
    assert!(storage.immediate_purge.is_closed());
}

#[test]
fn strict_unit_get_disk_info_rejects_a_nul_path_before_filesystem_access() {
    let host = PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() };
    let error = crate::cmd::xl_storage::err_error::get_disk_info(&host, "invalid\0path").unwrap_err();
    let io_error = s3lite_errkit::find::<_, std::io::Error>(&error).expect("the OS path conversion rejects NUL");
    assert_eq!(io_error.kind(), std::io::ErrorKind::InvalidInput);
}

/// A directory this test makes for itself, taken away again when the test ends.
struct UnitDir {
    path: std::path::PathBuf,
}

impl UnitDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-xl-unit-dir-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> String {
        self.path.to_str().unwrap().to_string()
    }

    fn child(&self, name: &str) -> String {
        self.path.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for UnitDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn a_directory_of_the_drive_is_empty_only_when_it_holds_nothing() {
    let drive = unopened_drive();
    let empty = UnitDir::new("empty");
    let full = UnitDir::new("full");
    std::fs::write(full.child("part.1"), b"x").unwrap();
    std::fs::create_dir(full.child("prefix")).unwrap();
    let absent = empty.child("absent");
    let host = &*drive.host;

    assert!(is_dir_empty(host, &empty.path(), true), "the listing of the directory answers with nothing");
    assert!(!is_dir_empty(host, &full.path(), true), "the listing of the directory answers with its object");
    assert!(!is_dir_empty(host, &absent, true), "a directory that is not here is not reported empty");

    assert!(is_dir_empty(host, &empty.path(), false), "a directory with no entry carries only its own two links");
    assert!(!is_dir_empty(host, &full.path(), false), "an entry inside the directory raises its link count");
    assert!(!is_dir_empty(host, &absent, false), "a directory that is not here cannot be measured");

    let file = empty.child("a-file");
    std::fs::write(&file, b"x").unwrap();
    assert!(!is_dir_empty(host, &file, false), "a file is not a directory, however empty it is");
}

#[test]
fn the_metadata_of_a_destination_is_read_as_v2_and_dropped_when_it_cannot_be_read() {
    let drive = unopened_drive();
    let ctx = Ctx::background();
    let settings = drive.host.xl_meta_settings();
    let (_, meta_buf) = XlMetaV2::encode_file_info(settings, strict_unit_version("11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222", 1_000)).unwrap();

    let (meta, preserved) = drive.parse_dst_meta(&ctx, &meta_buf, "/drive/bucket/obj/xl.meta");
    assert!(!preserved, "a v2 meta is not legacy data");
    assert_eq!(meta.versions.len(), 1, "the version the destination already holds is read back");

    let mut broken = meta_buf[..8].to_vec();
    broken.extend_from_slice(b"this is not a meta at all");
    let (meta, preserved) = drive.parse_dst_meta(&ctx, &broken, "/drive/bucket/obj/xl.meta");
    assert!(!preserved, "a corrupt meta does not become legacy data");
    assert!(meta.versions.is_empty(), "a v2 meta that cannot be decoded is dropped");

    let (meta, preserved) = drive.parse_dst_meta(&ctx, b"hello", "/drive/bucket/obj/xl.meta");
    assert!(!preserved, "content of no known format is dropped");
    assert!(meta.versions.is_empty(), "nothing is carried over from content of no known format");
}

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

    let (meta, preserved) = drive.parse_dst_meta(&ctx, &buf, "/drive/bucket/obj/xl.json");
    assert!(preserved, "the data an xl.json describes has to survive the rename");
    assert_eq!(meta.versions.len(), 1, "the xl.json becomes one legacy version");
    let kept = &meta.versions[0];
    assert_eq!(kept.header.type_, s3lite_types::cmd::LEGACY_TYPE, "the xl.json becomes a legacy version of the object");
    assert!(!kept.meta.is_empty(), "the content of the xl.json is kept with the version");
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

    let (meta, preserved) = drive.parse_dst_meta(&ctx, &buf, "/drive/bucket/obj/xl.json");
    assert!(preserved, "the destination still says it was a legacy file");
    assert!(meta.versions.is_empty(), "an xl.json without a usable erasure layout adds no version");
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

// ---------------------------------------------------------------------------------------------
// What format.json decides about a drive: the drive that opens a directory, the disk ID it reads,
// its place in the set, and the DiskInfo it reports while it heals.
// ---------------------------------------------------------------------------------------------

/// `format.json` of a drive that is the only member of the first set of the first pool.
const FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"SIPMOD+PARITY"}}"#,
);
const DISK_ID: &str = "disk-a";

/// A host whose flags the test chooses: whether the server runs in CI, whether the drive is an
/// erasure-set SD card, whether this is a test run, and which drives count as the root disk
/// (`S3LITE_ROOTDISK_THRESHOLD_SIZE`).
struct ConfigHost {
    bus: crate::host::TraceBus,
    os: OsMetrics,
    cicd: bool,
    erasure_sd: bool,
    testing: bool,
    root_disk_threshold: u64,
    fs_sync: bool,
    plan: crate::host_faults_tests::FaultPlan,
}

impl ConfigHost {
    fn new() -> Self {
        Self {
            bus: s3lite_kernel::domain::kernel::pubsub::new(8),
            os: OsMetrics::default(),
            cicd: true,
            erasure_sd: false,
            testing: false,
            root_disk_threshold: 0,
            fs_sync: false,
            plan: crate::host_faults_tests::FaultPlan::new(),
        }
    }
}

impl XlStorageHost for ConfigHost {
    fn is_cicd(&self) -> bool {
        self.cicd
    }
    fn is_erasure_sd(&self) -> bool {
        self.erasure_sd
    }
    fn is_testing(&self) -> bool {
        self.testing
    }
    fn root_disk_threshold(&self) -> u64 {
        self.root_disk_threshold
    }
    fn fs_osync(&self) -> bool {
        self.fs_sync
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn os_fault(&self, call: crate::host::OsCall, path: &str) -> Option<std::io::Error> {
        self.plan.answer(call, path)
    }
}

/// The drive of `dir` before it is opened: no format loaded, no DiskInfo cache, no probe of the disk.
fn unopened_drive_at(dir: &UnitDir) -> XlStorage {
    let endpoint = new_endpoint(&dir.path()).unwrap();
    format_xl::new_xl_storage_unset(&endpoint, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap(), Ctx::background().child())
}

/// A drive opened on a directory of its own, at (pool 0, set 0, drive 0) of the layout. `format` is
/// written as `.s3lite.sys/format.json` before the drive is opened; `None` leaves the drive
/// unformatted and `Some("")` writes the empty file a truncated save leaves behind. The directory is
/// taken away again when the test ends.
fn try_open_drive(tag: &str, format: Option<&str>, host: ConfigHost, sys_dir: &str) -> (crate::prelude::Result<Arc<XlStorage>>, UnitDir) {
    let dir = UnitDir::new(tag);
    if let Some(bytes) = format {
        std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
        std::fs::write(dir.child(".s3lite.sys/format.json"), bytes).unwrap();
    }
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let opened = new_xl_storage(endpoint, false, Arc::new(host), SysDirs::new(sys_dir).unwrap());
    (opened, dir)
}

/// The usual case: a formatted drive of a server that runs in CI.
fn open_drive(tag: &str, format: &str) -> (Arc<XlStorage>, UnitDir) {
    let (opened, dir) = try_open_drive(tag, Some(format), ConfigHost::new(), ".s3lite.sys");
    (opened.unwrap(), dir)
}

/// The same drive for a server whose knobs the test has chosen (`fs_osync` and friends).
fn open_drive_with(tag: &str, format: &str, host: ConfigHost) -> (Arc<XlStorage>, UnitDir) {
    let (opened, dir) = try_open_drive(tag, Some(format), host, ".s3lite.sys");
    (opened.unwrap(), dir)
}

/// A drive opened on a directory of its own that holds no format.json at all.
fn open_unformatted_drive(tag: &str) -> (Arc<XlStorage>, UnitDir) {
    let (opened, dir) = try_open_drive(tag, None, ConfigHost::new(), ".s3lite.sys");
    (opened.unwrap(), dir)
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

#[tokio::test]
async fn a_format_json_that_is_not_json_is_refused_before_the_drive_is_used() {
    let (opened, _dir) = try_open_drive("bad-format", Some(r#"{"version":"1""#), ConfigHost::new(), ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(is(&error, StorageError::CorruptedFormat), "{error:#}");
}

#[tokio::test]
async fn a_format_json_that_names_a_disk_its_sets_do_not_hold_is_refused() {
    let foreign = FORMAT.replace(r#""this":"disk-a""#, r#""this":"disk-z""#);
    let (opened, _dir) = try_open_drive("unknown-disk", Some(&foreign), ConfigHost::new(), ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(error.to_string().contains("not found"), "the drive names a disk its own sets do not hold: {error:#}");
}

#[tokio::test]
async fn a_drive_that_is_not_where_its_format_json_puts_it_is_refused() {
    // format.json puts disk-a second in the first set; the endpoint says this drive is the first one.
    let misplaced = FORMAT.replace(r#""sets":[["disk-a"]]"#, r#""sets":[["other","disk-a"]]"#);
    let (opened, _dir) = try_open_drive("misplaced", Some(&misplaced), ConfigHost::new(), ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(is(&error, StorageError::InconsistentDisk), "{error:#}");
}

#[tokio::test]
async fn a_drive_that_gained_a_format_json_naming_another_place_is_inconsistent() {
    let (storage, dir) = open_unformatted_drive("ordering");
    let misplaced = FORMAT.replace(r#""sets":[["disk-a"]]"#, r#""sets":[["other","disk-a"]]"#);
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), &misplaced).unwrap();

    let error = storage.get_disk_id().unwrap_err();
    assert!(is(&error, StorageError::InconsistentDisk), "{error:#}");
    assert_eq!(storage.r_lock().disk_id, "", "an inconsistent drive remembers nothing");
}

#[tokio::test]
async fn a_drive_that_holds_the_system_volume_of_another_vendor_name_is_refused() {
    // The drive holds the volume `.s3lite.sys`; this server runs with the system directory of another vendor name.
    let (opened, dir) = try_open_drive("foreign", Some(FORMAT), ConfigHost::new(), ".acme.sys");
    let error = opened.err().unwrap();
    assert!(error.to_string().contains("of another vendor name"), "{error:#}");
    assert!(error.to_string().contains(".s3lite.sys"), "the refusal names what was found on the drive: {error:#}");
    assert!(error.to_string().contains("VENDOR_COMPAT=s3lite"), "and the setting that opens it: {error:#}");
    assert!(!std::path::Path::new(&dir.child(".acme.sys")).exists(), "nothing was created on the refused drive");
}

#[tokio::test]
async fn a_foreign_volume_is_refused_even_when_the_drive_has_its_own_format() {
    let (opened, dir) = try_open_drive("foreign-and-own", Some(FORMAT), ConfigHost::new(), ".s3lite.sys");
    drop(opened.unwrap());
    std::fs::create_dir_all(dir.child(".acme.sys")).unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let error = new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::standard()).err().unwrap();
    assert!(error.to_string().contains(".acme.sys"), "{error:#}");
    assert!(std::path::Path::new(&dir.child(".s3lite.sys/format.json")).is_file(), "the own volume is untouched");
}

#[tokio::test]
async fn a_drive_path_that_is_a_file_is_not_a_drive() {
    let dir = UnitDir::new("not-a-dir");
    let file = dir.child("a-file");
    std::fs::write(&file, b"x").unwrap();
    let mut endpoint = new_endpoint(&file).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    let error = new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()).err().unwrap();
    assert!(is(&error, StorageError::DiskNotDir), "{error:#}");
}

#[tokio::test]
async fn a_drive_path_below_a_file_names_the_answer_of_the_file_system() {
    let dir = UnitDir::new("below-a-file");
    let file = dir.child("a-file");
    std::fs::write(&file, b"x").unwrap();
    let mut endpoint = new_endpoint(&format!("{}/child/deeper", file)).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // The path leads nowhere: the drive is never created and the answer of the file system is kept.
    let error = new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()).err().unwrap();
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "{error:#}");
}

#[tokio::test]
async fn a_drive_of_a_server_that_treats_every_disk_as_the_root_disk_is_refused() {
    let mut host = ConfigHost::new();
    host.cicd = false;
    host.root_disk_threshold = u64::MAX; // S3LITE_ROOTDISK_THRESHOLD_SIZE: no drive of this server may be used
    let (opened, _dir) = try_open_drive("root-disk", Some(FORMAT), host, ".s3lite.sys");
    let error = opened.err().unwrap();
    assert!(is(&error, StorageError::DriveIsRoot), "{error:#}");
}

#[test]
fn the_disk_info_of_a_drive_that_is_the_root_disk_is_refused() {
    let dir = UnitDir::new("root-refresh");
    let mut host = ConfigHost::new();
    host.cicd = false;
    host.root_disk_threshold = u64::MAX;
    let endpoint = new_endpoint(&dir.path()).unwrap();
    let storage = format_xl::new_xl_storage_unset(&endpoint, Arc::new(host), SysDirs::new(".s3lite.sys").unwrap(), Ctx::background().child());

    let error = format_xl::refresh_disk_info(&storage).unwrap_err();
    assert!(is(&error, StorageError::DriveIsRoot), "the cache of the DiskInfo refuses a root drive too: {error:#}");
}

#[test]
fn the_disk_info_of_an_unformatted_drive_reports_that_it_is_healing() {
    let dir = UnitDir::new("unformatted-refresh");
    let storage = unopened_drive_at(&dir);

    // A drive without format.json has no ID: the DiskInfo says the drive has to be healed, and the
    // refresh itself fails so that the server does not treat it as a healthy member of a set.
    let error = format_xl::refresh_disk_info(&storage).unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
}

#[tokio::test]
async fn a_drive_reports_the_healing_tracker_it_holds() {
    use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};

    let (storage, dir) = open_drive("healing", FORMAT);
    let healing_file = dir.child(&format!("{}/{}", ".s3lite.sys/buckets", HEALING_TRACKER_FILENAME));
    assert!(storage.healing().is_none(), "a drive that never healed holds no tracker");

    // A tracker file truncated by a interrupted save is reported and ignored, not taken for a heal.
    std::fs::write(&healing_file, b"").unwrap();
    assert!(storage.healing().is_none(), "an empty tracker file heals nothing");

    // A tracker of a healing that is still running: the drive reads it back and the DiskInfo of the
    // refresh says that this drive is healing.
    let mut tracker = new_healing_tracker();
    tracker.id = DISK_ID.to_string();
    tracker.heal_id = "heal-1".to_string();
    tracker.finished = false;
    std::fs::write(&healing_file, tracker.marshal_msg(Vec::new()).unwrap()).unwrap();
    let found = storage.healing().expect("the tracker of a running heal is read back");
    assert_eq!(found.id, DISK_ID);
    assert_eq!(found.heal_id, "heal-1");
    assert!(!found.finished, "the heal of this drive has not ended");

    let info = format_xl::refresh_disk_info(&storage).unwrap();
    assert_eq!(info.id, DISK_ID, "a formatted drive names itself");
    assert!(info.healing, "a drive with a running heal reports itself as healing");

    // A tracker file that cannot be read at all is reported and ignored.
    std::fs::remove_file(&healing_file).unwrap();
    std::fs::create_dir(&healing_file).unwrap();
    assert!(storage.healing().is_none(), "a tracker that is a directory is no tracker");
}

#[tokio::test]
async fn a_drive_reads_the_metadata_of_an_object_without_its_inline_data() {
    let (storage, dir) = open_drive("read-meta", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut info = new_file_info("a/b.txt", 5, 2);
    info.volume = "photos".to_string();
    info.version_id = "11111111-1111-4111-8111-111111111111".to_string();
    info.size = 5;
    info.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    info.data = Some(b"hello".to_vec());
    info.parts = vec![ObjectPartInfo { number: 1, size: 5, actual_size: 5, mod_time: info.mod_time, ..Default::default() }];
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "a/b.txt" }, info.clone()).await.unwrap();

    let meta = dir.child("photos/a/b.txt/xl.meta");
    let buffer = storage.read_metadata(&ctx, &meta).await.unwrap();
    let whole = std::fs::read(&meta).unwrap();
    assert!(!buffer.is_empty(), "the metadata of the object is read back");
    assert!(buffer.len() < whole.len(), "the metadata read stops before the inline payload");
    assert_eq!(&whole[..buffer.len()], buffer.as_slice(), "what the drive returns is the head of xl.meta");

    // A call that is already over is answered before the file is opened.
    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = storage.read_metadata(&canceled, &meta).await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");

    // A path the drive refuses to look at at all.
    let error = storage.read_metadata(&ctx, ".").await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");

    // A file that is not there: the answer of the file system is kept.
    let error = storage.read_metadata(&ctx, &dir.child("photos/nothing/xl.meta")).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOENT), "{error:#}");

    // A directory has no metadata.
    let error = storage.read_metadata(&ctx, &dir.child("photos/a/b.txt")).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::EISDIR), "{error:#}");

    // A file that is not an xl.meta of this format is handed back as it is: the drive only skips
    // the inline payload of metadata whose header it recognizes.
    std::fs::create_dir_all(dir.child("photos/junk")).unwrap();
    std::fs::write(dir.child("photos/junk/xl.meta"), b"not an xl.meta at all").unwrap();
    let buffer = storage.read_metadata(&ctx, &dir.child("photos/junk/xl.meta")).await.unwrap();
    assert_eq!(buffer, b"not an xl.meta at all".to_vec(), "an xl.meta of an unknown header is read in full");

    // An xl.meta whose header the drive knows but whose minor version it does not: the read is
    // refused and the refusal names the file.
    std::fs::create_dir_all(dir.child("photos/newer")).unwrap();
    let mut unknown_minor = b"XL2 ".to_vec();
    unknown_minor.extend_from_slice(&[1, 0, 4, 0]);
    unknown_minor.extend_from_slice(&[0u8; 32]);
    std::fs::write(dir.child("photos/newer/xl.meta"), &unknown_minor).unwrap();
    let error = storage.read_metadata(&ctx, &dir.child("photos/newer/xl.meta")).await.unwrap_err();
    assert!(error.to_string().contains("unknown minor metadata version"), "{error:#}");
    assert!(error.to_string().contains("photos/newer/xl.meta"), "the refusal names the file: {error:#}");
}

#[tokio::test]
async fn a_metadata_file_cut_short_while_it_was_written_is_a_truncation_not_an_internal_error() {
    let (storage, dir) = open_drive("cut-meta", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // v1.1 metadata whose segment announces more bytes than the file holds: the writer stopped
    // half way, which is what a concurrent overwrite of xl.meta looks like to a reader.
    std::fs::create_dir_all(dir.child("photos/a/b.txt")).unwrap();
    let mut cut_short = b"XL2 ".to_vec();
    cut_short.extend_from_slice(&[1, 0, 1, 0]);
    cut_short.extend_from_slice(&[0xc5, 0x03, 0xe8]);
    cut_short.extend_from_slice(&[0u8; 10]);
    std::fs::write(dir.child("photos/a/b.txt/xl.meta"), &cut_short).unwrap();

    let error = storage.read_metadata(&ctx, &dir.child("photos/a/b.txt/xl.meta")).await.unwrap_err();
    assert!(s3lite_errkit::is_end_or_truncated(&error), "a cut short xl.meta stays a truncation: {error:#}");
    assert!(error.to_string().contains("photos/a/b.txt/xl.meta"), "the refusal still names the file: {error:#}");

    // v1.2 carries a CRC, so the reader clamps its second window to the size of the file and
    // then compares what it has with the announced length: a v1.2 file that stops early is
    // reported as corruption, and that stays an error worth logging.
    std::fs::create_dir_all(dir.child("photos/corrupt")).unwrap();
    let mut corrupt = b"XL2 ".to_vec();
    corrupt.extend_from_slice(&[1, 0, 2, 0]);
    corrupt.extend_from_slice(&[0xc5, 0x03, 0xe8]);
    corrupt.extend_from_slice(&[0u8; 10]);
    std::fs::write(dir.child("photos/corrupt/xl.meta"), &corrupt).unwrap();

    let error = storage.read_metadata(&ctx, &dir.child("photos/corrupt/xl.meta")).await.unwrap_err();
    assert!(!s3lite_errkit::is_end_or_truncated(&error), "a metadata shorter than it announces is corruption: {error:#}");
    assert!(error.to_string().contains("buffer shorter than expected"), "{error:#}");
}

#[tokio::test]
async fn a_drive_of_an_erasure_set_on_an_sd_card_is_opened_without_direct_io() {
    let mut host = ConfigHost::new();
    host.erasure_sd = true;
    host.testing = true;
    let (opened, _dir) = try_open_drive("erasure-sd", Some(FORMAT), host, ".s3lite.sys");
    let storage = opened.unwrap();
    assert!(!storage.o_direct, "a drive of an erasure set on an SD card never pays for O_DIRECT");
}

#[tokio::test]
async fn a_scan_of_a_drive_without_an_installed_scanner_names_the_missing_hook() {
    let (storage, _dir) = open_drive("scanner", FORMAT);
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let request = crate::host::NsScanRequest {
        cache: s3lite_types::reloc::usage_cache::DataUsageCache::default(),
        updates: Some(sender),
        scan_mode: crate::admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
    };

    let error = storage.ns_scanner(&Ctx::background(), request).await.unwrap_err();
    assert!(error.to_string().contains("data scanner is not installed"), "{error:#}");
    assert!(receiver.recv().await.is_none(), "the updates channel of a refused scan is closed");
    assert_eq!(storage.scanning.load(std::sync::atomic::Ordering::SeqCst), 0, "the drive counts no scan once the call is over");
}

#[tokio::test]
async fn the_counters_of_a_drive_live_in_extended_attributes_of_its_format_file() {
    let (storage, _dir) = open_drive("counters", FORMAT);

    assert_eq!(storage.get_delete_attribute(), 0, "a drive that never deleted counts nothing");
    storage.set_write_attribute(11).unwrap();
    storage.set_delete_attribute(7).unwrap();
    assert_eq!(storage.get_write_attribute(), 11, "the writes of this drive are remembered");
    assert_eq!(storage.get_delete_attribute(), 7, "the deletes of this drive are remembered");
}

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
// ---------------------------------------------------------------------------------------------
// The names a rename, a check and a stat refuse before they touch the drive, the volumes they
// resolve first, the xl.json of a drive that was never migrated, and the rule that decides
// whether a drive is the root disk.
// ---------------------------------------------------------------------------------------------

use crate::cmd::xl_storage::err_error::get_disk_info;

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

/// The `format.json` of a drive of the old layout: `CRCMOD` is the distribution algorithm of the
/// drives whose objects were written as `xl.json` and never migrated to `xl.meta`.
const LEGACY_FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"CRCMOD"}}"#,
);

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

// ---------------------------------------------------------------------------------------------
// The stages of a rename: what a drive does when one step of committing a staged object fails.
// ---------------------------------------------------------------------------------------------

/// A staged version whose payload is inline in its xl.meta, as RenameData receives it.
fn inline_upload(volume: &str, name: &str, version_id: &str, payload: &[u8]) -> FileInfo {
    let mut info = new_file_info(name, 2, 2);
    info.volume = volume.to_string();
    info.name = name.to_string();
    info.version_id = version_id.to_string();
    info.size = payload.len() as i64;
    info.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    info.data = Some(payload.to_vec());
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: payload.len() as i64,
        actual_size: payload.len() as i64,
        mod_time: info.mod_time,
        ..Default::default()
    }];
    info
}

/// A staged version whose payload lives in a data directory of its own.
fn staged_upload(volume: &str, name: &str, version_id: &str, data_dir: &str) -> FileInfo {
    let mut info = inline_upload(volume, name, version_id, b"");
    info.data = None;
    info.data_dir = data_dir.to_string();
    info.size = 4;
    info.parts = vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: info.mod_time, ..Default::default() }];
    info
}

/// A rename inside one volume, from the name an object was staged under to its final name.
fn rename_within(volume: &str, from: &str, to: &str) -> RenameMove {
    RenameMove { src: StoragePath::new(volume, from), dst: StoragePath::new(volume, to) }
}

/// True when the directory of this drive holds `name`.
fn holds(dir: &UnitDir, name: &str) -> bool {
    std::path::Path::new(&dir.child(name)).exists()
}

const VERSION_A: &str = "11111111-1111-4111-8111-111111111111";
const DATA_A: &str = "33333333-3333-4333-8333-333333333333";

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

// ---------------------------------------------------------------------------------------------
// The version a drive is asked to delete or to update: the guards of its path, the metadata it
// cannot use, and the version the object does not have.
// ---------------------------------------------------------------------------------------------

/// An `xl.meta` with the header of this format and content no reader can parse: bit-rot of the metadata itself.
const ROTTEN_XL_META: &[u8] = b"XL2 1   not a version at all";

/// The `xl.meta` of the layout that predates the indexed one: a JSON object the drive converts on read. Its object
/// has no data directory of its own, which that layout leaves out entirely.
const LEGACY_JSON_XL_META: &[u8] = concat!(
    r#"{"version":"1.0.1","format":"xl","stat":{"size":4,"modTime":"2023-11-14T22:13:20Z"},"#,
    r#""erasure":{"algorithm":"EC:4+2","data":4,"parity":2,"blockSize":4194304,"index":0,"distribution":[0,1,2,3,4,5]}}"#,
).as_bytes();

const VERSION_B: &str = "22222222-2222-4222-8222-222222222222";

/// The request of DeleteVersion for the current version of `path`, as the object layer sends it.
fn delete_req<'a>(volume: &'a str, path: &'a str, fi: FileInfo) -> DeleteVersionReq<'a> {
    DeleteVersionReq { volume, path, fi, force_del_marker: false, opts: s3lite_types::cmd::DeleteOptions::default() }
}

/// A FileInfo carrying the one user metadata entry UpdateMetadata requires.
fn with_user_metadata(name: &str) -> FileInfo {
    let mut info = new_file_info(name, 4, 2);
    info.metadata.insert("X-Amz-Meta-Uid".to_string(), "uid-1".to_string());
    info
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

// ---------------------------------------------------------------------------------------------
// The abandoned data of an object: the data directories and the inline entries that its own
// metadata does not reference.
// ---------------------------------------------------------------------------------------------

/// A uuid-named data directory of an object that none of its versions refers to.
const STRAY_DIR: &str = "44444444-4444-4444-8444-444444444444";

/// An inline data entry of an object that none of its versions refers to.
const STALE_INLINE_DIR: &str = "55555555-5555-5555-8555-555555555555";

/// The `xl.meta` of an object holding one inline version, plus an inline data entry no version of it names.
fn meta_with_stale_inline(drive: &XlStorage, payload: &[u8]) -> Vec<u8> {
    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.add_version(inline_upload("photos", "obj", VERSION_A, payload)).unwrap();
    xl.data.replace(STALE_INLINE_DIR, b"leftover");
    xl.append_to(vec![]).unwrap()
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

// ---------------------------------------------------------------------------------------------
// What a drive answers when its own directory, its format.json or the server that owns it fails:
// the DiskInfo cache it keeps, the trash cleaner it spawns, and the probes it makes while opening.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_replaced_delete_marker_names_no_data_directory_and_leaves_the_object_alone() {
    let mut xl = XlMetaV2::default();
    let mut marker = inline_upload("photos", "obj", VERSION_A, b"");
    marker.data = None;
    marker.deleted = true;
    xl.add_version(marker).unwrap();
    xl.add_version(inline_upload("photos", "obj", VERSION_B, b"second")).unwrap();

    // The version being replaced is a delete marker: it carries no data directory at all, so the drive
    // neither purges anything nor reports an old directory for the caller to trash.
    let mut response = RenameDataResp::default();
    replace_version_data(&mut xl, VERSION_A, false, &mut response);
    assert!(response.old_data_dir.is_empty(), "a delete marker owns no data directory to hand back");
    assert!(xl.find_version_str(VERSION_A).is_ok(), "the marker itself is left in the object");
    assert_eq!(xl.data.find(VERSION_B), Some(b"second".as_slice()), "the payload of the version that stays is untouched");
}

#[test]
fn the_disk_info_cache_of_a_drive_that_was_dropped_says_the_drive_is_gone() {
    let (storage, _dir) = open_drive("cache-dropped", FORMAT);

    // The mover of a drive keeps only the cache, not the drive: it can still ask for the DiskInfo after
    // the last drive of the server has been let go.
    let cache = storage.disk_info_cache.clone();
    drop(storage);

    let error = err_of(cache.get_with_ctx());
    assert_eq!(error.to_string(), "xlStorage dropped", "the cache refuses to invent a DiskInfo for a drive that is gone");
}

#[test]
fn the_disk_info_of_a_drive_whose_directory_is_gone_reports_the_missing_disk() {
    let (storage, dir) = open_drive("drive-gone", FORMAT);

    // The drive was opened happily; later the cache refreshes its DiskInfo and the directory is no longer there.
    std::fs::remove_dir_all(dir.path()).unwrap();
    let error = err_of(format_xl::refresh_disk_info(&storage));
    assert!(is(&error, StorageError::DiskNotFound), "a drive whose directory vanished is a missing disk: {error:#}");
}

/// A host whose `format.json` migration hook answers like the erasure layer of a server that cannot read the file.
struct FaultyMigrateHost {
    bus: crate::host::TraceBus,
    os: OsMetrics,
    code: i32,
}

impl XlStorageHost for FaultyMigrateHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn format_migrate(&self, _export: &str, _sys_dirs: &SysDirs) -> crate::prelude::Result<(Vec<u8>, std::fs::Metadata)> {
        Err(errno(self.code))
    }
}

#[tokio::test]
async fn a_drive_whose_format_json_the_server_cannot_migrate_is_refused() {
    let dir = UnitDir::new("migrate-fault");
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), FORMAT).unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // The server was allowed to read the file but refused the migration: the drive is not treated as
    // unformatted, it is refused with the answer of the migration.
    let host = FaultyMigrateHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default(), code: libc::EACCES };
    let error = err_of(new_xl_storage(endpoint, false, Arc::new(host), SysDirs::new(".s3lite.sys").unwrap()));
    assert!(is(&error, StorageError::DiskAccessDenied), "a refused format.json is a refused drive: {error:#}");
    assert!(std::fs::metadata(dir.child(".s3lite.sys/config")).is_err(), "nothing was created on a drive that was refused");
}

#[tokio::test]
async fn a_drive_whose_format_json_puts_it_in_another_set_of_the_pool_is_refused() {
    // format.json puts disk-a in the second set of the layout; the endpoint says this drive is in the first one.
    let misplaced = FORMAT.replace(r#""sets":[["disk-a"]]"#, r#""sets":[["other"],["disk-a"]]"#);
    let (opened, _dir) = try_open_drive("wrong-set", Some(&misplaced), ConfigHost::new(), ".s3lite.sys");

    let error = err_of(opened);
    assert!(is(&error, StorageError::InconsistentDisk), "the set of the layout and the set of the endpoint must agree: {error:#}");
}

#[tokio::test]
async fn a_drive_whose_trash_volume_name_is_taken_by_a_file_is_refused() {
    let dir = UnitDir::new("trash-is-file");
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), FORMAT).unwrap();
    std::fs::write(dir.child(".s3lite.sys/tmp"), b"not a directory").unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // The drive cannot make the volumes it needs below its system directory, so it is never opened.
    let error = err_of(new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()));
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "the file standing where the trash directory belongs answers with the file system: {error:#}");
}

#[tokio::test]
async fn the_trash_cleaner_a_drive_starts_when_it_opens_ends_with_the_context_of_the_drive() {
    let dir = UnitDir::new("purge-shutdown");
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), FORMAT).unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // clean_up is what makes new_xl_storage spawn the cleaner of the immediate-purge queue.
    let storage = new_xl_storage(endpoint, true, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()).unwrap();
    assert!(!storage.immediate_purge.is_closed(), "the cleaner has taken the queue and keeps it open");

    // The server shuts the drive down: the cleaner sees the cancellation and returns, which closes the queue.
    storage.immediate_purge_cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !storage.immediate_purge.is_closed() {
            tokio::task::yield_now().await;
        }
    }).await.expect("the trash cleaner of the drive did not end with its context");
}

#[tokio::test]
async fn a_drive_whose_path_leaves_no_room_for_the_file_of_its_direct_io_probe_is_refused() {
    // The drive directory itself still fits into the path limit of the file system, but the temporary file
    // the O_DIRECT probe writes below its trash volume does not.
    let base = UnitDir::new("long-drive-path");
    let mut drive = base.path();
    while drive.len() + 254 <= 4060 {
        drive.push('/');
        drive.push_str(&"d".repeat(253));
    }
    let tail = 4060 - drive.len() - 1;
    drive.push('/');
    drive.push_str(&"e".repeat(tail));
    std::fs::create_dir_all(&drive).unwrap();
    std::fs::create_dir_all(format!("{drive}/.s3lite.sys")).unwrap();
    std::fs::write(format!("{drive}/.s3lite.sys/format.json"), FORMAT).unwrap();
    assert_eq!(drive.len(), 4060, "the drive path itself is inside the limit of the file system");

    let mut endpoint = new_endpoint(&drive).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let error = err_of(new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()));
    assert_eq!(carried_errno(&error), Some(libc::ENAMETOOLONG), "the probe file of the drive does not fit under its path: {error:#}");
    assert!(std::fs::metadata(format!("{drive}/.s3lite.sys/tmp/.trash")).is_ok_and(|meta| meta.is_dir()), "the volumes of the drive were made before the probe failed");
}

// ---------------------------------------------------------------------------------------------
// The listing, the metadata read and the trash of a version delete when the file system itself
// refuses the path of the object.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_listing_of_a_path_the_file_system_cannot_open_answers_what_the_file_system_said() {
    let (storage, dir) = open_drive("list-dir-loop", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // A link that points at itself: the file system refuses to open it for reading. That is neither a
    // missing directory nor a missing volume, so the drive does not go looking for the access error of
    // the volume behind it and answers with the error it was given.
    std::os::unix::fs::symlink("loop", dir.child("photos/loop")).unwrap();
    let error = storage.list_dir(&ctx, "", &StoragePath::new("photos", "loop"), -1).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "the listing keeps the answer of the file system: {error:#}");
    assert!(!is(&error, StorageError::FileNotFound), "a link that loops back on itself is not a missing directory: {error:#}");
    assert!(!is(&error, StorageError::VolumeAccessDenied), "the volume of the listing is there and readable: {error:#}");
}

#[tokio::test]
async fn a_version_delete_on_a_drive_of_the_old_layout_names_the_object_that_holds_neither_metadata_file() {
    let (storage, dir) = open_drive("delete-legacy-both-absent", LEGACY_FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    let volume_dir = storage.get_vol_dir("photos").unwrap();

    // An object directory of a legacy drive that holds no metadata at all: the drive reads xl.meta, is
    // told it is missing, then looks for the xl.json of the old layout and reports that second read.
    std::fs::create_dir_all(dir.child("photos/old")).unwrap();
    let error = storage.read_meta_for_delete_versions(&ctx, "photos", &volume_dir, "old").unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "a legacy object with neither metadata file is a missing object: {error:#}");

    // The same delete for an object that does hold its old metadata takes the whole object directory:
    // that file is the only metadata of the object, and it held its last version.
    std::fs::create_dir_all(dir.child("photos/kept")).unwrap();
    std::fs::write(dir.child("photos/kept/xl.json"), LEGACY_JSON_XL_META).unwrap();
    storage.delete_file_versions(&ctx, "photos", "kept", &[new_file_info("kept", 4, 2)]).await.unwrap();
    assert!(!holds(&dir, "photos/kept"), "the object directory of the old metadata is removed with the metadata");
}

#[tokio::test]
async fn the_data_directory_of_a_removed_version_that_has_nowhere_in_the_trash_to_go_stops_the_delete() {
    let (storage, dir) = open_drive("delete-trash-blocked", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // An object with one version whose payload lives in a data directory of its own.
    let version = staged_upload("photos", "obj", VERSION_A, DATA_A);
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, version.clone()).await.unwrap();
    std::fs::create_dir_all(dir.child(format!("photos/obj/{DATA_A}").as_str())).unwrap();

    // The temporary volume of the drive holds a plain file where the trash of the drive belongs, so the
    // data directory has nowhere to be moved to. A path the drive cannot reach is refused access, not
    // reported as missing, and the delete of the version stops there.
    std::fs::remove_dir_all(dir.child(".s3lite.sys/tmp")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/tmp"), b"not a directory").unwrap();

    let error = storage.delete_file_versions(&ctx, "photos", "obj", &[version]).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "the trash directory of the drive cannot be made: {error:#}");
    assert!(std::path::Path::new(&dir.child(format!("photos/obj/{DATA_A}").as_str())).is_dir(), "the payload of the version is left where it is");
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "the metadata is not rewritten when the data directory of the removed version could not be moved");
}

#[tokio::test]
async fn the_delete_of_an_object_whose_only_version_is_a_delete_marker_trashes_no_data_directory() {
    let (storage, dir) = open_drive("delete-marker-alone", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // A delete marker: a version with no payload and no data directory of its own, so the delete of it
    // has nothing to move to the trash once the version is out of the metadata.
    let mut marker = inline_upload("photos", "obj", VERSION_B, b"");
    marker.data = None;
    marker.deleted = true;
    marker.size = 0;
    marker.parts = Vec::new();
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, marker.clone()).await.unwrap();
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "the marker is the whole metadata of the object");

    storage.delete_file_versions(&ctx, "photos", "obj", &[marker]).await.unwrap();
    assert!(!holds(&dir, "photos/obj"), "the metadata of an object whose last version was a delete marker goes away with it");
}

#[tokio::test]
async fn a_version_delete_that_asks_for_a_version_id_the_drive_cannot_read_is_answered_for_a_delete() {
    let (storage, dir) = open_drive("delete-version-id-unreadable", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, inline_upload("photos", "obj", VERSION_A, b"hello")).await.unwrap();

    // The caller names a version id the drive cannot read and says the version it removes is a delete.
    // A version that is not there is ignored only for a plain delete; for a delete the drive answers
    // with what it found instead of quietly doing nothing.
    let mut asked = new_file_info("obj", 4, 2);
    asked.volume = "photos".to_string();
    asked.version_id = "not-a-version-id".to_string();
    asked.deleted = true;
    asked.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    let error = storage.delete_file_versions(&ctx, "photos", "obj", &[asked]).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "the version id of a delete is read whatever the object holds: {error:#}");
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "nothing of the object is touched for a version id the drive cannot read");
}

#[tokio::test]
async fn the_cleaner_of_an_immediate_purge_ends_when_the_drive_that_spawned_it_is_gone() {
    let mut drive = unopened_drive();
    let ctx = Ctx::background();

    // The drive no longer holds a sending end of its immediate purge queue, which is what a dropped
    // drive leaves while the cleaner it spawned still holds the receiving end: the cleaner finds that
    // no directory can ever arrive on the queue and ends instead of waiting for one.
    let (unused_tx, _unused_rx) = tokio::sync::mpsc::channel::<String>(1);
    let last_sender = std::mem::replace(&mut drive.immediate_purge, unused_tx);
    drop(last_sender);

    tokio::time::timeout(std::time::Duration::from_secs(10), drive.cleanup_trash_immediate_callers(&ctx)).await.unwrap();
}

// ---------------------------------------------------------------------------------------------
// A write the device refuses, and the format file of a drive that is no longer the file it was
// opened on.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_write_to_a_target_that_answers_that_it_holds_no_more_space_stops_at_the_write() {
    let (storage, dir) = open_drive("write-full-device", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // /dev/full answers every write with ENOSPC, exactly as a volume that has run out of space does.
    // The drive opens the target, hands it the payload, and the write is what fails; the drive then
    // shortens the file to say that it wrote only partly and returns what the device answered.
    std::os::unix::fs::symlink("/dev/full", dir.child("photos/full")).unwrap();
    let error = storage.write_all(&ctx, "photos", "full", vec![7u8; 10]).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOSPC), "the payload never reached the device: {error:#}");
    assert_eq!(std::fs::read_link(dir.child("photos/full")).unwrap(), std::path::Path::new("/dev/full"), "the target of the failed write is left as it was");
}

#[tokio::test]
async fn the_append_of_a_payload_to_a_target_that_answers_that_it_holds_no_more_space_stops_at_the_write() {
    let (storage, dir) = open_drive("append-full-device", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // The same device under the append that the healing of old-format objects uses: the file opens,
    // the bytes are handed to it, and the device refuses them.
    std::os::unix::fs::symlink("/dev/full", dir.child("photos/full")).unwrap();
    let error = storage.append_file(&ctx, "photos", "full", vec![9u8; 8]).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOSPC), "the appended payload never reached the device: {error:#}");
    assert_eq!(std::fs::read_link(dir.child("photos/full")).unwrap(), std::path::Path::new("/dev/full"), "the append left the target alone");
}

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

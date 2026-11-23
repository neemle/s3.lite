//! The mapping of OS errors to storage errors. A drive cannot be made to fail with an I/O error, a refused access (the
//! tests run as root) or an exhausted descriptor table, so these cases are pinned on errors built from the errno.
use super::part_02_new_xl_storage_inner::{disk_info_err, format_migrate_err};
use super::part_04_impl_xl_storage::list_vols_err;
use super::part_05_impl_xl_storage::almost_filled;
use super::part_06_impl_xl_storage::rename_legacy_err;
use super::part_07_impl_xl_storage::{direct_open_error, read_file_open_error, write_open_error};
use super::part_09_impl_xl_storage::delete_file_error;
use super::part_11_impl_xl_storage::rename_part_error;
use super::super::*;
use crate::prelude::Error;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use super::*;

fn errno(code: i32) -> Error {
    std::io::Error::from_raw_os_error(code).into()
}

fn is(err: &Error, want: StorageError) -> bool {
    s3lite_errkit::has(err, &want)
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_direct_io_probe_is_skipped_on_the_file_system_that_is_known_to_support_it() {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-xfs-{}", std::process::id()));
    let host = Arc::new(PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() });
    let endpoint = new_endpoint(directory.to_str().unwrap()).unwrap();
    let storage = new_xl_storage(endpoint, false, host, SysDirs::new(".minio.sys").unwrap()).unwrap();
    let writable_checks = || std::fs::read_dir(directory.join(".minio.sys/tmp/.trash")).unwrap().count();
    let before = writable_checks();
    storage.check_o_direct_disk_support("XFS").unwrap();
    assert_eq!(writable_checks(), before, "no probe file was written");
    let _ = std::fs::remove_dir_all(&directory);
}

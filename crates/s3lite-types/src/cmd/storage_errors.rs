//! PORT OF go-src/cmd/storage-errors.go (192 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::subsys_log::storage_log_if;
use crate::cmd::xl_storage_errors::{
    is_sys_err_invalid_arg, is_sys_err_io, is_sys_err_is_dir, is_sys_err_no_space,
    is_sys_err_not_dir, is_sys_err_too_many_files, os_is_not_exist, os_is_permission,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

// StorageError is the typed form of the storage-layer sentinels. The `Display` text of a variant is the wire
// string that travels between nodes (it is compared by `toStorageErr` on the receiving side): it is frozen and pinned
// by tests/wire_error_codes.rs. Match with `s3lite_errkit::has(&err, &StorageError::X)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, thiserror::Error)]
pub enum StorageError {
    /// ErrMaxVersionsExceeded return error beyond 10000 (default) versions per object
    #[error("maximum versions exceeded, please delete few versions to proceed")]
    MaxVersionsExceeded,
    /// Unexpected error, requires manual intervention.
    #[error("unexpected error, please report this issue at the s3.lite issue tracker")]
    Unexpected,
    /// Corrupted format.
    #[error("corrupted format")]
    CorruptedFormat,
    /// Corrupted backend.
    #[error("corrupted backend")]
    CorruptedBackend,
    /// Unformatted disk found.
    #[error("unformatted drive found")]
    UnformattedDisk,
    /// Inconsistent disk found.
    #[error("inconsistent drive found")]
    InconsistentDisk,
    /// When disk does not support O_DIRECT flag.
    #[error("drive does not support O_DIRECT")]
    UnsupportedDisk,
    /// Cannot create volume or files when disk is full.
    #[error("drive path full")]
    DiskFull,
    /// Cannot use storage disk if its not a directory
    #[error("drive is not directory or mountpoint")]
    DiskNotDir,
    /// Cannot find the underlying configured disk anymore.
    #[error("drive not found")]
    DiskNotFound,
    /// Indicates if the disk has an on-going request in progress.
    #[error("drive still did not complete the request")]
    DiskOngoingReq,
    /// Cannot use the disk since its a root disk.
    #[error("drive is part of root drive, will not be used")]
    DriveIsRoot,
    /// Remote disk is faulty.
    #[error("remote drive is faulty")]
    FaultyRemoteDisk,
    /// Disk is faulty.
    #[error("drive is faulty")]
    FaultyDisk,
    /// We don't have write permissions on disk.
    #[error("drive access denied")]
    DiskAccessDenied,
    /// Cannot find the file.
    #[error("file not found")]
    FileNotFound,
    /// The staged xl.meta disappeared between the
    /// data rename and the meta-file commit; a write-quorum failure, not
    /// a missing object.
    #[error("commit metadata is missing")]
    CommitMetaMissing,
    /// Cannot find requested file version.
    #[error("file version not found")]
    FileVersionNotFound,
    /// Too many open files.
    #[error("too many open files, please increase 'ulimit -n'")]
    TooManyOpenFiles,
    /// Given file name is too long than supported length.
    #[error("file name too long")]
    FileNameTooLong,
    /// Cannot create same volume again.
    #[error("volume already exists")]
    VolumeExists,
    /// Not of regular file type.
    #[error("not of regular file type")]
    IsNotRegular,
    /// Cannot find the path.
    #[error("path not found")]
    PathNotFound,
    /// Cannot find the volume.
    #[error("volume not found")]
    VolumeNotFound,
    /// Volume not empty.
    #[error("volume is not empty")]
    VolumeNotEmpty,
    /// Cannot access volume, insufficient permissions.
    #[error("volume access denied")]
    VolumeAccessDenied,
    /// Cannot access file, insufficient permissions.
    #[error("file access denied")]
    FileAccessDenied,
    /// File has an unexpected size, or is not readable
    #[error("file is corrupted")]
    FileCorrupt,
    /// The algo for bit-rot hash
    /// verification is empty or invalid.
    #[error("bit-rot hash algorithm is invalid")]
    BitrotHashAlgoInvalid,
    /// Rename across devices not allowed.
    #[error("Rename across devices not allowed, please fix your backend configuration")]
    CrossDeviceLink,
    /// Returned when less data available than what was requested.
    #[error("less data available than what was requested")]
    LessData,
    /// Returned when more data was sent by the caller than what it was supposed to.
    #[error("more data was sent than what was advertised")]
    MoreData,
    /// Indicates readDirFn to return without further applying the fn()
    /// NOTE(port): errors.New sentinel modelled with StorageErr (compare by value).
    #[error("done for now")]
    DoneForNow,
    /// ErrSkipFile returned by the fn() for readDirFn() when it needs
    /// to proceed to next entry.
    #[error("skip this file")]
    SkipFile,
    #[error("ignore this file's contribution toward data-usage")]
    IgnoreFileContrib,
    /// ErrXLBackend XL drive mode requires fresh deployment.
    #[error("XL backend requires fresh drive")]
    XLBackend,
    /// The drive id of the request does not match the drive (storage REST server).
    #[error("drive stale")]
    DiskStale,
}

impl s3lite_errkit::WireCode for StorageError {
    const ALL: &'static [StorageError] = &[
        StorageError::MaxVersionsExceeded,
        StorageError::Unexpected,
        StorageError::CorruptedFormat,
        StorageError::CorruptedBackend,
        StorageError::UnformattedDisk,
        StorageError::InconsistentDisk,
        StorageError::UnsupportedDisk,
        StorageError::DiskFull,
        StorageError::DiskNotDir,
        StorageError::DiskNotFound,
        StorageError::DiskOngoingReq,
        StorageError::DriveIsRoot,
        StorageError::FaultyRemoteDisk,
        StorageError::FaultyDisk,
        StorageError::DiskAccessDenied,
        StorageError::FileNotFound,
        StorageError::CommitMetaMissing,
        StorageError::FileVersionNotFound,
        StorageError::TooManyOpenFiles,
        StorageError::FileNameTooLong,
        StorageError::VolumeExists,
        StorageError::IsNotRegular,
        StorageError::PathNotFound,
        StorageError::VolumeNotFound,
        StorageError::VolumeNotEmpty,
        StorageError::VolumeAccessDenied,
        StorageError::FileAccessDenied,
        StorageError::FileCorrupt,
        StorageError::BitrotHashAlgoInvalid,
        StorageError::CrossDeviceLink,
        StorageError::LessData,
        StorageError::MoreData,
        StorageError::DoneForNow,
        StorageError::SkipFile,
        StorageError::IgnoreFileContrib,
        StorageError::XLBackend,
        StorageError::DiskStale,
    ];
}

// Collection of basic errors.
pub(crate) const BASE_ERRS: [StorageError; 3] = [StorageError::DiskNotFound, StorageError::FaultyDisk, StorageError::FaultyRemoteDisk];

pub const BASE_IGNORED_ERRS: [StorageError; 3] = BASE_ERRS;

// Is a one place function which converts all os.PathError
// into a more FS object layer friendly form, converts
// known errors into their typed form for top level
// interpretation.
pub fn os_err_to_file_err(err: impl Into<Option<anyhow::Error>>) -> Option<anyhow::Error> {
    let err: Option<anyhow::Error> = err.into();
    let err = err?;
    if os_is_not_exist(&err) {
        return Some(StorageError::FileNotFound.into());
    }
    if os_is_permission(&err) {
        return Some(StorageError::FileAccessDenied.into());
    }
    if is_sys_err_not_dir(&err) || is_sys_err_is_dir(&err) {
        return Some(StorageError::FileNotFound.into());
    }
    if is_sys_err_too_many_files(&err) {
        return Some(StorageError::TooManyOpenFiles.into());
    }
    if is_sys_err_io(&err) {
        return Some(StorageError::FaultyDisk.into());
    }
    if is_sys_err_invalid_arg(&err) {
        storage_log_if(&GLOBAL_CONTEXT, &err, &[]);
        // For some odd calls with O_DIRECT reads
        // filesystems can return EINVAL, handle
        // these as FileNotFound instead.
        return Some(StorageError::FileNotFound.into());
    }
    if is_sys_err_no_space(&err) {
        return Some(StorageError::DiskFull.into());
    }
    Some(err)
}



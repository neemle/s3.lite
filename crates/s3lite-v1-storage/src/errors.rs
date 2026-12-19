//! What a drive answers, as the errors the server tells apart.

use s3lite_stored_model::DriveError;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;

/// The error of the server that a drive's answer stands for.
pub(crate) fn storage_error(error: DriveError) -> anyhow::Error {
    match error {
        DriveError::FileNotFound => StorageError::FileNotFound.into(),
        DriveError::VersionNotFound => StorageError::FileVersionNotFound.into(),
        DriveError::VolumeNotFound => StorageError::VolumeNotFound.into(),
        DriveError::VolumeExists => StorageError::VolumeExists.into(),
        DriveError::VolumeNotEmpty => StorageError::VolumeNotEmpty.into(),
        DriveError::FileAccessDenied => StorageError::FileAccessDenied.into(),
        DriveError::NameTooLong => StorageError::FileNameTooLong.into(),
        DriveError::FileCorrupt => StorageError::FileCorrupt.into(),
        DriveError::CommitRecordMissing => StorageError::CommitMetaMissing.into(),
        DriveError::Unformatted => StorageError::UnformattedDisk.into(),
        DriveError::InconsistentDrive => StorageError::InconsistentDisk.into(),
        DriveError::CorruptedFormat => StorageError::CorruptedFormat.into(),
        DriveError::CorruptedBackend => StorageError::CorruptedBackend.into(),
        DriveError::DriveFull => StorageError::DiskFull.into(),
        DriveError::NotADirectory => StorageError::DiskNotDir.into(),
        DriveError::DriveNotFound => StorageError::DiskNotFound.into(),
        DriveError::DriveAccessDenied => StorageError::DiskAccessDenied.into(),
        DriveError::FaultyDrive => StorageError::FaultyDisk.into(),
        DriveError::TooManyOpenFiles => StorageError::TooManyOpenFiles.into(),
        DriveError::InvalidArgument => RequestError::InvalidArgument.into(),
        DriveError::MethodNotAllowed => RequestError::MethodNotAllowed.into(),
        DriveError::PathNotFound => StorageError::PathNotFound.into(),
        DriveError::LessData => StorageError::LessData.into(),
        DriveError::MoreData => StorageError::MoreData.into(),
        DriveError::TooManyVersions => StorageError::MaxVersionsExceeded.into(),
        DriveError::Canceled => s3lite_ctx::CtxError::Canceled.into(),
        DriveError::UploadNotFound
        | DriveError::PartFileNotFound
        | DriveError::OlderForm
        | DriveError::ForeignSystemDirectory
        | DriveError::Unexpected(_) => StorageError::Unexpected.into(),
    }
}

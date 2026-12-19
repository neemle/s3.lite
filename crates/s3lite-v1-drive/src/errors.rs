use s3lite_stored_model::{DriveError, LayoutError, MetadataError, ShardError};
use std::io::{self, ErrorKind};

const INPUT_OUTPUT: i32 = 5;
const TOO_MANY_OPEN_FILES: i32 = 24;

/// How an answer of the operating system reads as an answer of a drive.
pub(crate) fn from_io(error: &io::Error) -> DriveError {
    match error.raw_os_error() {
        Some(INPUT_OUTPUT) => DriveError::FaultyDrive,
        Some(TOO_MANY_OPEN_FILES) => DriveError::TooManyOpenFiles,
        _ => from_kind(error.kind()),
    }
}

fn from_kind(kind: ErrorKind) -> DriveError {
    match kind {
        ErrorKind::NotFound | ErrorKind::NotADirectory => DriveError::FileNotFound,
        ErrorKind::IsADirectory | ErrorKind::InvalidInput => DriveError::FileNotFound,
        ErrorKind::PermissionDenied => DriveError::FileAccessDenied,
        ErrorKind::StorageFull => DriveError::DriveFull,
        ErrorKind::InvalidFilename => DriveError::NameTooLong,
        other => DriveError::Unexpected(other),
    }
}

pub(crate) fn from_layout(error: LayoutError) -> DriveError {
    match error {
        LayoutError::InvalidVolume => DriveError::VolumeNotFound,
        LayoutError::InvalidPath => DriveError::FileAccessDenied,
        LayoutError::NameTooLong | LayoutError::KeyTooLong => DriveError::NameTooLong,
        LayoutError::NoDriveIdentity => DriveError::DriveNotFound,
        LayoutError::OfflineDrive | LayoutError::UnlistedDrive => DriveError::InconsistentDrive,
        LayoutError::UnreadableRecord(_) => DriveError::CorruptedFormat,
        LayoutError::ForeignSystemDirectory | LayoutError::TwoSystemDirectories => DriveError::ForeignSystemDirectory,
        _ => DriveError::InvalidArgument,
    }
}

pub(crate) fn from_metadata(error: MetadataError) -> DriveError {
    match error {
        MetadataError::Invalid(_) => DriveError::InvalidArgument,
        MetadataError::TooManyVersions => DriveError::TooManyVersions,
        MetadataError::OlderForm => DriveError::OlderForm,
        _ => DriveError::FileCorrupt,
    }
}

pub(crate) fn from_shards(_: ShardError) -> DriveError {
    DriveError::FileCorrupt
}

/// Turns "nothing there" into success.
pub(crate) fn unless_missing(result: io::Result<()>) -> Result<(), DriveError> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(from_io(&error)),
    }
}

/// `None` when there is nothing there.
pub(crate) fn found<T>(result: io::Result<T>) -> Result<Option<T>, DriveError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(error) => Err(from_io(&error)),
    }
}

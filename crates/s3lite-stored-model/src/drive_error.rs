use std::fmt;
use std::io::ErrorKind;

/// What one drive answers to a call it cannot serve. Servers name a kind to each other by its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveError {
    FileNotFound,
    VersionNotFound,
    VolumeNotFound,
    VolumeExists,
    VolumeNotEmpty,
    FileAccessDenied,
    NameTooLong,
    FileCorrupt,
    CommitRecordMissing,
    Unformatted,
    InconsistentDrive,
    CorruptedFormat,
    CorruptedBackend,
    DriveFull,
    NotADirectory,
    DriveNotFound,
    DriveAccessDenied,
    FaultyDrive,
    TooManyOpenFiles,
    InvalidArgument,
    PathNotFound,
    LessData,
    MoreData,
    UploadNotFound,
    PartFileNotFound,
    MethodNotAllowed,
    TooManyVersions,
    OlderForm,
    ForeignSystemDirectory,
    Canceled,
    Unexpected(ErrorKind),
}

impl DriveError {
    fn text(self) -> &'static str {
        match self {
            Self::FileNotFound => "file not found",
            Self::VersionNotFound => "file version not found",
            Self::VolumeNotFound => "volume not found",
            Self::VolumeExists => "volume already exists",
            Self::VolumeNotEmpty => "volume is not empty",
            Self::FileAccessDenied => "file access denied",
            Self::NameTooLong => "file name too long",
            Self::FileCorrupt => "file is corrupted",
            Self::CommitRecordMissing => "commit metadata is missing",
            Self::Unformatted => "unformatted drive found",
            Self::InconsistentDrive => "inconsistent drive found",
            Self::CorruptedFormat => "corrupted format",
            Self::CorruptedBackend => "corrupted backend",
            Self::DriveFull => "drive path full",
            Self::NotADirectory => "drive is not directory or mountpoint",
            Self::DriveNotFound => "drive not found",
            _ => self.further_text(),
        }
    }

    fn further_text(self) -> &'static str {
        match self {
            Self::DriveAccessDenied => "drive access denied",
            Self::FaultyDrive => "drive is faulty",
            Self::TooManyOpenFiles => "too many open files",
            Self::InvalidArgument => "invalid argument",
            Self::PathNotFound => "path not found",
            Self::LessData => "less data",
            Self::MoreData => "more data",
            Self::UploadNotFound => "upload id not found",
            Self::PartFileNotFound => "part file not found",
            Self::MethodNotAllowed => "method not allowed",
            Self::TooManyVersions => "too many versions of one object",
            Self::OlderForm => "record of an older form",
            Self::ForeignSystemDirectory => "a drive holds the system directory of another product",
            Self::Canceled => "request canceled",
            _ => "unexpected drive error",
        }
    }
}

impl fmt::Display for DriveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.text())
    }
}

impl std::error::Error for DriveError {}

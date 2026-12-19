use crate::{DriveError, Location, PartState};
use std::io::ErrorKind;

#[test]
fn every_error_kind_has_the_text_servers_exchange() {
    let expected = [
        (DriveError::FileNotFound, "file not found"),
        (DriveError::VersionNotFound, "file version not found"),
        (DriveError::VolumeNotFound, "volume not found"),
        (DriveError::VolumeExists, "volume already exists"),
        (DriveError::VolumeNotEmpty, "volume is not empty"),
        (DriveError::FileAccessDenied, "file access denied"),
        (DriveError::NameTooLong, "file name too long"),
        (DriveError::FileCorrupt, "file is corrupted"),
        (DriveError::CommitRecordMissing, "commit metadata is missing"),
        (DriveError::Unformatted, "unformatted drive found"),
        (DriveError::InconsistentDrive, "inconsistent drive found"),
        (DriveError::CorruptedFormat, "corrupted format"),
        (DriveError::CorruptedBackend, "corrupted backend"),
        (DriveError::DriveFull, "drive path full"),
        (DriveError::NotADirectory, "drive is not directory or mountpoint"),
        (DriveError::DriveNotFound, "drive not found"),
        (DriveError::DriveAccessDenied, "drive access denied"),
        (DriveError::FaultyDrive, "drive is faulty"),
    ];
    for (error, text) in expected {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn the_kinds_without_an_exchanged_text_read_plainly() {
    let expected = [
        (DriveError::TooManyOpenFiles, "too many open files"),
        (DriveError::InvalidArgument, "invalid argument"),
        (DriveError::PathNotFound, "path not found"),
        (DriveError::LessData, "less data"),
        (DriveError::MoreData, "more data"),
        (DriveError::UploadNotFound, "upload id not found"),
        (DriveError::PartFileNotFound, "part file not found"),
        (DriveError::MethodNotAllowed, "method not allowed"),
        (DriveError::TooManyVersions, "too many versions of one object"),
        (DriveError::OlderForm, "record of an older form"),
        (DriveError::ForeignSystemDirectory, "a drive holds the system directory of another product"),
        (DriveError::Canceled, "request canceled"),
        (DriveError::Unexpected(ErrorKind::Other), "unexpected drive error"),
    ];
    for (error, text) in expected {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_location_and_the_part_codes() {
    let at = Location::new("bucket", "key");
    assert_eq!((at.volume, at.path), ("bucket", "key"));
    assert_eq!(PartState::FileCorrupt as u8, 5);
    assert_eq!(PartState::Unknown as u8, 0);
}

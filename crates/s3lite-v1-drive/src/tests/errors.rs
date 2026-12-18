use crate::errors::{found, from_io, from_layout, from_metadata, from_shards, unless_missing};
use s3lite_stored_model::{DriveError, LayoutError, MetadataError, ShardError};
use std::io::{self, ErrorKind};

#[test]
fn the_answers_of_the_operating_system() {
    let expected = [
        (ErrorKind::NotFound, DriveError::FileNotFound),
        (ErrorKind::NotADirectory, DriveError::FileNotFound),
        (ErrorKind::IsADirectory, DriveError::FileNotFound),
        (ErrorKind::InvalidInput, DriveError::FileNotFound),
        (ErrorKind::PermissionDenied, DriveError::FileAccessDenied),
        (ErrorKind::StorageFull, DriveError::DriveFull),
        (ErrorKind::InvalidFilename, DriveError::NameTooLong),
        (ErrorKind::Other, DriveError::Unexpected(ErrorKind::Other)),
    ];
    for (kind, answer) in expected {
        assert_eq!(from_io(&io::Error::from(kind)), answer);
    }
    assert_eq!(from_io(&io::Error::from_raw_os_error(5)), DriveError::FaultyDrive);
    assert_eq!(from_io(&io::Error::from_raw_os_error(24)), DriveError::TooManyOpenFiles);
}

#[test]
fn the_refusals_of_the_layout() {
    let expected = [
        (LayoutError::InvalidVolume, DriveError::VolumeNotFound),
        (LayoutError::InvalidPath, DriveError::FileAccessDenied),
        (LayoutError::NameTooLong, DriveError::NameTooLong),
        (LayoutError::KeyTooLong, DriveError::NameTooLong),
        (LayoutError::NoDriveIdentity, DriveError::DriveNotFound),
        (LayoutError::OfflineDrive, DriveError::InconsistentDrive),
        (LayoutError::UnlistedDrive, DriveError::InconsistentDrive),
        (LayoutError::UnreadableRecord("x".to_string()), DriveError::CorruptedFormat),
        (LayoutError::ForeignSystemDirectory, DriveError::ForeignSystemDirectory),
        (LayoutError::TwoSystemDirectories, DriveError::ForeignSystemDirectory),
        (LayoutError::InvalidPartNumber, DriveError::InvalidArgument),
    ];
    for (error, answer) in expected {
        assert_eq!(from_layout(error), answer);
    }
}

#[test]
fn the_refusals_of_the_record_and_shard_formats() {
    assert_eq!(from_metadata(MetadataError::Invalid("x")), DriveError::InvalidArgument);
    assert_eq!(from_metadata(MetadataError::TooManyVersions), DriveError::TooManyVersions);
    assert_eq!(from_metadata(MetadataError::OlderForm), DriveError::OlderForm);
    assert_eq!(from_metadata(MetadataError::Corrupt("x")), DriveError::FileCorrupt);
    assert_eq!(from_shards(ShardError::Invalid("x")), DriveError::FileCorrupt);
}

#[test]
fn what_is_missing_is_not_an_error() {
    let missing = || io::Error::from(ErrorKind::NotFound);
    let denied = || io::Error::from(ErrorKind::PermissionDenied);
    assert_eq!(unless_missing(Ok(())), Ok(()));
    assert_eq!(unless_missing(Err(missing())), Ok(()));
    assert_eq!(unless_missing(Err(denied())), Err(DriveError::FileAccessDenied));
    assert_eq!(found(Ok(1)), Ok(Some(1)));
    assert_eq!(found::<u8>(Err(missing())), Ok(None));
    assert_eq!(found::<u8>(Err(denied())), Err(DriveError::FileAccessDenied));
}

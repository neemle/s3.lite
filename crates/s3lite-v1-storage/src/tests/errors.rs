use crate::errors::storage_error;
use s3lite_stored_model::DriveError;
use std::io::ErrorKind;

#[test]
fn every_answer_of_a_drive_is_an_error_of_the_server() {
    let answers = [
        DriveError::FileNotFound,
        DriveError::VersionNotFound,
        DriveError::VolumeNotFound,
        DriveError::VolumeExists,
        DriveError::VolumeNotEmpty,
        DriveError::FileAccessDenied,
        DriveError::NameTooLong,
        DriveError::FileCorrupt,
        DriveError::CommitRecordMissing,
        DriveError::Unformatted,
        DriveError::InconsistentDrive,
        DriveError::CorruptedFormat,
        DriveError::CorruptedBackend,
        DriveError::DriveFull,
        DriveError::NotADirectory,
        DriveError::DriveNotFound,
        DriveError::DriveAccessDenied,
        DriveError::FaultyDrive,
        DriveError::TooManyOpenFiles,
        DriveError::InvalidArgument,
        DriveError::PathNotFound,
        DriveError::LessData,
        DriveError::MoreData,
        DriveError::UploadNotFound,
        DriveError::PartFileNotFound,
        DriveError::MethodNotAllowed,
        DriveError::TooManyVersions,
        DriveError::OlderForm,
        DriveError::ForeignSystemDirectory,
        DriveError::Canceled,
        DriveError::Unexpected(ErrorKind::Other),
    ];
    let texts: Vec<String> = answers.into_iter().map(|answer| storage_error(answer).to_string()).collect();
    assert!(texts.iter().all(|text| !text.is_empty()));
    assert_eq!(texts[0], "file not found");
    assert_eq!(texts[2], "volume not found");
    assert_eq!(storage_error(DriveError::UploadNotFound).to_string(), "Specified Upload ID is not found");
    assert_eq!(storage_error(DriveError::Unexpected(ErrorKind::BrokenPipe)).to_string(), "broken pipe");
}

#[tokio::test]
async fn a_call_of_the_drive_that_panics_is_an_error_not_a_panic() {
    let pair = super::Pair::new();
    let answer = pair.new.on_drive(|_| -> Result<(), DriveError> { panic!("the call fails") }).await;
    assert!(answer.is_err());
}

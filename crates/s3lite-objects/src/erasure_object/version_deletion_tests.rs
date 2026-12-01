//! What one version delete answers per drive: a drive that is gone, and a purge
//! that treats an already absent version as done.
use crate::cmd::{StorageAPI, StorageError};
use crate::erasure_object::version_deletion::VersionDeletion;
use crate::object_version_revision_tests::object_info;
use crate::restore_generation_tests::drive::MetadataDrive;
use std::sync::Arc;

// One version delete of the report of the test, purging or not.
fn deletion(purge: bool) -> VersionDeletion {
    VersionDeletion { bucket: "reports".into(), object: "report.csv".into(), file_info: object_info(), force_del_marker: false, purge }
}

// A drive that answers every read of the version with the given failure.
fn drive_answering(failure: StorageError) -> Arc<dyn StorageAPI> {
    Arc::new(MetadataDrive::new(Err(failure)))
}

#[tokio::test]
async fn a_drive_that_is_gone_refuses_the_version_delete() {
    let error = deletion(false).apply(None).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound), "no drive, no delete: {error:#}");
}

#[tokio::test]
async fn a_purge_treats_an_already_absent_version_as_done() {
    for failure in [StorageError::FileNotFound, StorageError::FileVersionNotFound] {
        assert!(deletion(true).apply(Some(drive_answering(failure.clone()))).await.is_ok(), "the version is already gone: {failure:?}");
    }
}

#[tokio::test]
async fn a_delete_that_is_not_a_purge_reports_the_absent_version() {
    let error = deletion(false).apply(Some(drive_answering(StorageError::FileNotFound))).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "a plain delete still answers what the drive said: {error:#}");
}

#[tokio::test]
async fn a_drive_that_failed_is_never_a_completed_purge() {
    let error = deletion(true).apply(Some(drive_answering(StorageError::FaultyDisk))).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "a broken drive is not an absent version: {error:#}");
}

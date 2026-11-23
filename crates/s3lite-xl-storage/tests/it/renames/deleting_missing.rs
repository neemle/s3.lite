use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSource, StoragePath};
use s3lite_types::cmd::{DeleteOptions, FileInfo, FileInfoVersions, RenameOptions, UpdateMetadataOpts};
use uuid::Uuid;
use crate::renames::object_data::{cancelled, object_dir};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_version_of_a_missing_volume_or_a_directory_xl_meta_fails_typed() {
    let drive = bucket_drive("delvolume").await;
    let error = drive
        .api()
        .delete_version(
            &ctx(),
            StoragePath::new("no-such-volume", "obj"),
            object_version("obj", "", 1),
            DeleteVersionOpts { force_del_marker: false, opts: Default::default() },
        )
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    // xl.meta that is a directory reads as missing: the object does not exist.
    std::fs::create_dir_all(drive.path("bucket-a/dirmeta/xl.meta")).unwrap();
    let error = drive
        .api()
        .delete_version(
            &ctx(),
            StoragePath::new(BUCKET, "dirmeta"),
            object_version("dirmeta", "", 1),
            DeleteVersionOpts { force_del_marker: false, opts: Default::default() },
        )
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_versions_in_bulk_skips_unknown_versions_and_reports_each_object() {
    let drive = bucket_drive("delbulk").await;
    let kept = Uuid::new_v4().to_string();
    let gone = Uuid::new_v4().to_string();
    put_version(&drive, "multi", object_version("multi", &kept, 1_700_000_000)).await;
    put_version(&drive, "multi", object_version("multi", &gone, 1_700_000_100)).await;
    put_version(&drive, "single", object_version("single", "", 1_700_000_000)).await;
    let mut marker = object_version("multi", &Uuid::new_v4().to_string(), 1_700_000_200);
    marker.deleted = true;

    let versions = vec![
        FileInfoVersions { volume: BUCKET.into(), name: "multi".into(), versions: vec![object_version("multi", &gone, 1_700_000_100), object_version("multi", &Uuid::new_v4().to_string(), 5)], ..Default::default() },
        FileInfoVersions { volume: BUCKET.into(), name: "single".into(), versions: vec![object_version("single", "", 1_700_000_000)], ..Default::default() },
        FileInfoVersions { volume: BUCKET.into(), name: "ghost".into(), versions: vec![object_version("ghost", "", 1)], ..Default::default() },
        FileInfoVersions { volume: BUCKET.into(), name: "multi".into(), versions: vec![marker], ..Default::default() },
    ];
    let errors = drive.api().delete_versions(&ctx(), BUCKET.into(), versions, DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "the unknown version is ignored: {:?}", errors[0]);
    assert!(errors[1].is_none());
    assert!(is_storage_err(errors[2].as_ref().unwrap(), &SE::FileNotFound), "{:?}", errors[2]);
    assert!(errors[3].is_none(), "a delete marker that is not there is nothing to delete: {:?}", errors[3]);
    assert!(get_version(&drive, "multi", &kept).await.is_ok(), "the other version stays");
    assert!(get_version(&drive, "multi", &gone).await.is_err());
    assert!(!object_dir(&drive, "single").exists(), "the last version takes the object with it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_versions_of_a_missing_volume_and_with_a_canceled_context_reports_every_object() {
    let drive = bucket_drive("delbulkerr").await;
    let versions = vec![FileInfoVersions { name: "obj".into(), versions: vec![object_version("obj", "", 1)], ..Default::default() }];
    let errors = drive.api().delete_versions(&ctx(), "no-such-volume".into(), versions.clone(), DeleteOptions::default()).await;
    assert!(is_storage_err(errors[0].as_ref().unwrap(), &SE::VolumeNotFound), "{:?}", errors[0]);

    let errors = drive.xl.delete_versions(&cancelled(), BUCKET, versions.clone(), DeleteOptions::default()).await;
    assert!(errors[0].is_some(), "a canceled context fails the object");
    let errors = drive.api().delete_versions(&cancelled(), BUCKET.into(), versions, DeleteOptions::default()).await;
    assert!(errors[0].is_some(), "and the drive refuses the call");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn updating_metadata_refuses_empty_metadata_missing_objects_and_files_that_are_not_xl_meta() {
    use s3lite_types::domain::types::RequestError;
    let drive = bucket_drive("updbad").await;
    let update = |name: &'static str, file_info: FileInfo| {
        let storage = drive.disk.clone();
        async move {
            storage.update_metadata(&ctx(), StoragePath::new(BUCKET, name), file_info, UpdateMetadataOpts::default()).await
        }
    };
    let mut empty = object_version("obj", "", 1);
    empty.metadata.clear();
    let error = update("obj", empty).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");

    let error = update("ghost", object_version("ghost", &Uuid::new_v4().to_string(), 1)).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "{error:#}");
    let error = update("ghost", object_version("ghost", "", 1)).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");

    std::fs::create_dir_all(drive.path("bucket-a/notmeta")).unwrap();
    std::fs::write(drive.path("bucket-a/notmeta/xl.meta"), b"this is not an xl.meta").unwrap();
    let error = update("notmeta", object_version("notmeta", "", 1)).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "{error:#}");
}

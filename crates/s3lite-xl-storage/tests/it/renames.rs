//! RenameData and the delete / update paths that go with it, on current and on legacy (xl.json) drives, including the
//! failures that must leave nothing behind.
use crate::common::{
    BUCKET, Drive, bucket_drive, ctx, get_version, is_storage_err, object_version, put_version,
    rename_in, stage_data, staged_move,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSource, StoragePath};
use s3lite_types::cmd::{
    DeleteOptions, FileInfo, FileInfoVersions, RenameOptions, StorageError as SE, UpdateMetadataOpts,
};
use uuid::Uuid;

fn cancelled() -> Ctx {
    let context = Ctx::background().child();
    context.cancel();
    context
}

fn object_dir(drive: &Drive, object: &str) -> std::path::PathBuf {
    drive.path(&format!("{BUCKET}/{object}"))
}

fn names_in(path: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(path).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().to_string()).collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_healing_rename_replaces_the_data_of_the_same_data_dir_and_reports_no_old_data_dir() {
    let drive = bucket_drive("healrename").await;
    let mut file_info = object_version("obj", "", 1_700_000_000);
    rename_in(&drive, "stage-1", "obj", &file_info).await.unwrap();

    file_info.set_healing();
    stage_data(&drive, "stage-2", &file_info, &[9u8; 1000]).await;
    let response = drive
        .api()
        .rename_data(&ctx(), staged_move("stage-2", "obj"), file_info.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(response.old_data_dir, "", "a healed version replaces itself: nothing for the caller to purge");
    let part = object_dir(&drive, &format!("obj/{}/part.1", file_info.data_dir));
    assert_eq!(std::fs::read(part).unwrap(), vec![9u8; 1000], "the healed data is the staged data");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overwriting_a_version_keeps_a_backup_of_its_xl_meta_that_an_undone_write_restores() {
    let drive = bucket_drive("undowrite").await;
    let version_id = Uuid::new_v4().to_string();
    let first = object_version("obj", &version_id, 1_700_000_000);
    let second = object_version("obj", &version_id, 1_700_000_100);
    rename_in(&drive, "stage-1", "obj", &first).await.unwrap();
    let response = rename_in(&drive, "stage-2", "obj", &second).await.unwrap();
    assert_eq!(response.old_data_dir, first.data_dir);
    let backup = object_dir(&drive, &format!("obj/{}/xl.meta.bkp", first.data_dir));
    assert!(backup.is_file(), "the xl.meta of the replaced version is kept in its old data dir");

    // The overwrite is undone: the only version goes away and the backup becomes the xl.meta again.
    let opts = DeleteOptions { undo_write: true, old_data_dir: first.data_dir.clone(), ..Default::default() };
    drive.api()
        .delete_version(
            &ctx(),
            StoragePath::new(BUCKET, "obj"),
            second.clone(),
            DeleteVersionOpts { force_del_marker: false, opts },
        )
        .await
        .unwrap();
    assert_eq!(get_version(&drive, "obj", &version_id).await.unwrap().data_dir, first.data_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_staged_upload_in_the_multipart_volume_is_committed_and_its_staging_dir_removed() {
    let drive = bucket_drive("mprename").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    let bytes = vec![5u8; 1000];
    let mut reader = &bytes[..];
    let path = StoragePath::new(".minio.sys/multipart", format!("upload-1/{}/part.1", file_info.data_dir));
    drive.api()
        .create_file(&ctx(), String::new(), path, FileSource { size: 1000, reader: &mut reader })
        .await
        .unwrap();
    let mv = s3lite_ports::ports::storage::RenameMove {
        src: StoragePath::new(".minio.sys/multipart", "upload-1"),
        dst: StoragePath::new(BUCKET, "obj"),
    };
    drive.api().rename_data(&ctx(), mv, file_info.clone(), RenameOptions::default()).await.unwrap();
    assert!(!drive.path(".minio.sys/multipart/upload-1").exists(), "the upload directory is gone");
    assert_eq!(std::fs::read(object_dir(&drive, &format!("obj/{}/part.1", file_info.data_dir))).unwrap(), bytes);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_with_inline_data_commits_without_a_data_dir() {
    let drive = bucket_drive("inlinerename").await;
    let mut file_info = object_version("obj", "", 1_700_000_000);
    file_info.data_dir = String::new();
    file_info.size = 100;
    file_info.parts[0].size = 100;
    file_info.parts[0].actual_size = 100;
    file_info.data = Some(vec![3u8; 100]);
    file_info.set_inline_data();
    drive.api()
        .rename_data(&ctx(), staged_move("stage-inline", "obj"), file_info, RenameOptions::default())
        .await
        .unwrap();
    assert_eq!(names_in(&object_dir(&drive, "obj")), ["xl.meta"], "nothing but the xl.meta is on the drive");
    let mut options = s3lite_types::reloc::xl_consts::ReadOptions::default();
    options.read_data = true;
    let loc = s3lite_ports::ports::storage::VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(BUCKET, "obj"),
        version_id: String::new(),
    };
    let read = drive.api().read_version(&ctx(), loc, options).await.unwrap();
    assert_eq!(read.data, Some(vec![3u8; 100]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rename_with_a_canceled_context_is_refused_and_not_reported_as_a_failure() {
    let drive = bucket_drive("cancelrename").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    stage_data(&drive, "stage-c", &file_info, &[1u8; 1000]).await;
    let mv = staged_move("stage-c", "obj");
    let error = drive.xl.rename_data(&cancelled(), &mv, file_info, RenameOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("cancel"), "{error:#}");
    assert!(!object_dir(&drive, "obj/xl.meta").exists(), "nothing was committed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rename_whose_staged_data_is_missing_fails_and_leaves_no_object_directory() {
    let drive = bucket_drive("missingdata").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    let error = drive
        .api()
        .rename_data(&ctx(), staged_move("stage-none", "deep/er/obj"), file_info, RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
    assert!(!drive.path("bucket-a/deep").exists(), "the directories the failed rename created are removed again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rename_of_the_wrong_volume_or_a_long_name_is_refused_before_anything_moves() {
    let drive = bucket_drive("badrename").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    let mut mv = staged_move("stage-x", "obj");
    mv.dst.volume = "no-such-volume".to_string();
    let error = drive.api().rename_data(&ctx(), mv, file_info.clone(), RenameOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    let long = "n".repeat(300);
    let error = drive
        .api()
        .rename_data(&ctx(), staged_move("stage-x", &long), file_info, RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renaming_over_an_object_below_a_file_is_access_denied() {
    let drive = bucket_drive("belowfile").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    rename_in(&drive, "stage-1", "obj", &file_info).await.unwrap();
    // `obj/xl.meta` is a file: an object named below it cannot exist.
    let error = rename_in(&drive, "stage-2", "obj/xl.meta/child", &object_version("child", "", 1)).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_free_version_marks_the_null_version_that_an_unversioned_overwrite_replaces() {
    let drive = bucket_drive("freeversion").await;
    rename_in(&drive, "stage-1", "obj", &object_version("obj", "", 1_700_000_000)).await.unwrap();
    let response = rename_in(&drive, "stage-2", "obj", &object_version("obj", "", 1_700_000_100)).await.unwrap();
    assert!(!response.old_data_dir.is_empty());
    assert_eq!(get_version(&drive, "obj", "").await.unwrap().mod_time.unix(), 1_700_000_100);
}

// ---- deleting and updating versions ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_directory_object_goes_through_delete() {
    let drive = bucket_drive("deldirobj").await;
    std::fs::create_dir_all(drive.path("bucket-a/dir/")).unwrap();
    drive.api()
        .delete_version(
            &ctx(),
            StoragePath::new(BUCKET, "dir/"),
            object_version("dir/", "", 1),
            DeleteVersionOpts { force_del_marker: false, opts: Default::default() },
        )
        .await
        .unwrap();
    assert!(!drive.path("bucket-a/dir").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forced_delete_marker_creates_the_xl_meta_of_a_missing_object() {
    let drive = bucket_drive("forcemarker").await;
    let mut marker = object_version("ghost", &Uuid::new_v4().to_string(), 1_700_000_000);
    marker.deleted = true;
    drive.api()
        .delete_version(
            &ctx(),
            StoragePath::new(BUCKET, "ghost"),
            marker.clone(),
            DeleteVersionOpts { force_del_marker: true, opts: Default::default() },
        )
        .await
        .unwrap();
    assert!(get_version(&drive, "ghost", &marker.version_id).await.unwrap().deleted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_version_that_is_not_there_names_the_missing_thing() {
    let drive = bucket_drive("delmissing").await;
    let opts = || DeleteVersionOpts { force_del_marker: false, opts: Default::default() };
    let with_id = object_version("ghost", &Uuid::new_v4().to_string(), 1);
    let error = drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "ghost"), with_id, opts()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileVersionNotFound), "{error:#}");
    let without_id = object_version("ghost", "", 1);
    let error = drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "ghost"), without_id, opts()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");

    // An xl.meta without content holds no version either.
    std::fs::create_dir_all(drive.path("bucket-a/empty")).unwrap();
    std::fs::write(drive.path("bucket-a/empty/xl.meta"), b"").unwrap();
    let error = drive
        .api()
        .delete_version(&ctx(), StoragePath::new(BUCKET, "empty"), object_version("empty", "", 1), opts())
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}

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

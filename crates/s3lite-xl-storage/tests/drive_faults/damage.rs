//! A drive whose metadata is damaged, whose files are not files, or that is gone: every operation says so.
use crate::fixture::{BUCKET, FIRST, FaultyHost, committed, ctx, version};
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, StoragePath, VersionLoc};
use s3lite_types::cmd::FileInfoVersions;
use s3lite_types::cmd::storage_errors::StorageError;

fn object() -> StoragePath {
    StoragePath::new(BUCKET, "obj")
}

#[tokio::test]
async fn damaged_metadata_is_refused_and_left_as_it_is() {
    let drive = committed(FaultyHost::new(false)).await;
    let metadata = drive.dir.join(BUCKET).join("obj").join("xl.meta");
    std::fs::write(&metadata, b"not metadata of any version").unwrap();
    let api = drive.api();
    let info = || version("obj", FIRST, 100);
    let location = VersionLoc { origvolume: String::new(), path: object(), version_id: String::new() };
    assert!(api.read_version(&ctx(), location, Default::default()).await.is_err());
    let options = DeleteVersionOpts { force_del_marker: false, opts: Default::default() };
    assert!(api.delete_version(&ctx(), object(), info(), options).await.is_err());
    assert!(api.update_metadata(&ctx(), object(), info(), Default::default()).await.is_err());
    // Cleaning leaves what it cannot read alone.
    assert!(api.clean_abandoned_data(&ctx(), BUCKET.to_string(), "obj".to_string()).await.is_ok());
    let versions = FileInfoVersions { volume: BUCKET.to_string(), name: "obj".to_string(), versions: vec![info()], ..Default::default() };
    let errors = api.delete_versions(&ctx(), BUCKET.to_string(), vec![versions], Default::default()).await;
    assert!(errors.iter().all(Option::is_some), "{errors:?}");
    assert_eq!(std::fs::read(&metadata).unwrap(), b"not metadata of any version");
}

#[tokio::test]
async fn a_read_of_what_is_no_file_says_why() {
    let drive = committed(FaultyHost::new(false)).await;
    std::fs::create_dir(drive.dir.join(BUCKET).join("folder")).unwrap();
    let cases = [
        ("missing", StorageError::FileNotFound),
        ("notes/below-a-file", StorageError::FileAccessDenied),
        ("folder", StorageError::IsNotRegular),
    ];
    for (path, expected) in cases {
        let mut bytes = [0u8; 1];
        let slice = FileSlice { offset: 0, buf: &mut bytes };
        let error = drive.api().read_file(&ctx(), StoragePath::new(BUCKET, path), slice, None).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &expected), "{path}: {error:#}");
    }
}

#[tokio::test]
async fn volume_operations_refuse_a_name_that_is_no_volume() {
    let drive = committed(FaultyHost::new(false)).await;
    let api = drive.api();
    for volume in ["", ".."] {
        let name = || volume.to_string();
        assert!(api.make_vol(&ctx(), name()).await.is_err(), "{volume:?}");
        assert!(api.stat_vol(&ctx(), name()).await.is_err(), "{volume:?}");
        assert!(api.delete_vol(&ctx(), name(), false).await.is_err(), "{volume:?}");
        assert!(api.delete_bulk(&ctx(), name(), vec!["notes".to_string()]).await.is_err(), "{volume:?}");
        assert!(api.read_parts(&ctx(), name(), vec!["obj/part.1.meta".to_string()]).await.is_err(), "{volume:?}");
        let cleaned = api.clean_abandoned_data(&ctx(), name(), "obj".to_string()).await;
        assert_eq!(cleaned.is_ok(), volume.is_empty(), "without a volume there is nothing to clean: {volume:?}");
        assert!(api.stat_info_file(&ctx(), name(), "obj".to_string(), false).await.is_err(), "{volume:?}");
    }
    assert!(api.read_all(&ctx(), BUCKET.to_string(), "notes".to_string()).await.is_ok(), "the bucket is untouched");
}

#[tokio::test]
async fn a_drive_that_is_gone_is_reported_as_not_found() {
    let drive = committed(FaultyHost::new(false)).await;
    std::fs::remove_dir_all(&drive.dir).unwrap();
    // The information of a drive is kept for a second.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let listed = drive.api().list_vols(&ctx()).await.unwrap_err();
    assert!(s3lite_errkit::has(&listed, &StorageError::DiskNotFound), "{listed:#}");
    let info = drive.api().disk_info(&ctx(), Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&info, &StorageError::DiskNotFound), "{info:#}");
}

//! Volumes: creation of the system volumes at open, MakeVol / StatVol / ListVols / DeleteVol and their errors.
use crate::common::*;
use s3lite_types::cmd::StorageError as SE;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opening_a_drive_creates_the_system_volumes() {
    let d = open_drive("sysvols");
    for rel in [
        ".minio.sys/tmp",
        ".minio.sys/tmp/.trash",
        ".minio.sys/multipart",
        ".minio.sys/config",
        ".minio.sys/buckets",
    ] {
        assert!(d.path(rel).is_dir(), "{rel} must exist after open");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn make_stat_list_and_delete_a_volume() {
    let d = open_drive("vols");
    let api = d.api();
    api.make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    api.make_vol(&ctx(), "bucket-b".to_string()).await.unwrap();
    assert!(
        d.path("bucket-a").is_dir(),
        "a volume is a directory directly below the drive root"
    );

    let vi = api.stat_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    assert_eq!(vi.name, "bucket-a");

    let mut names: Vec<String> = api
        .list_vols(&ctx())
        .await
        .unwrap()
        .into_iter()
        .map(|v| v.name)
        .collect();
    names.sort();
    assert!(
        names.contains(&"bucket-a".to_string()) && names.contains(&"bucket-b".to_string()),
        "{names:?}"
    );
    assert!(
        names.contains(&".minio.sys".to_string()),
        "the system volume is listed too: {names:?}"
    );

    api.delete_vol(&ctx(), "bucket-a".to_string(), false).await.unwrap();
    assert!(!d.path("bucket-a").exists());
    let error = api.stat_vol(&ctx(), "bucket-a".to_string()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn creating_a_volume_twice_reports_volume_exists() {
    let d = open_drive("volexists");
    d.api().make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    let error = d.api().make_vol(&ctx(), "bucket-a".to_string()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeExists), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn make_vol_bulk_ignores_existing_volumes() {
    let d = open_drive("volbulk");
    d.api().make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    d.xl.make_vol_bulk(&ctx(), vec!["bucket-a".into(), "bucket-b".into(), "bucket-c".into()])
        .await
        .unwrap();
    assert!(d.path("bucket-b").is_dir() && d.path("bucket-c").is_dir());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_non_empty_volume_needs_force() {
    let d = open_drive("volforce");
    let api = d.api();
    api.make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    api.write_all(&ctx(), "bucket-a".into(), "obj/xl.meta".into(), b"x".to_vec())
        .await
        .unwrap();
    let error = api.delete_vol(&ctx(), "bucket-a".to_string(), false).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotEmpty), "{error:#}");
    assert!(
        d.path("bucket-a/obj/xl.meta").exists(),
        "a refused delete keeps the content"
    );
    api.delete_vol(&ctx(), "bucket-a".to_string(), true).await.unwrap();
    assert!(
        !d.path("bucket-a").exists(),
        "a forced delete removes the volume with its content"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn volume_names_cannot_leave_the_drive() {
    let d = open_drive("voltrav");
    let api = d.api();
    for bad in ["..", ".", "", "../escape", "a/../../escape", "bucket-a/.."] {
        let error = api.stat_vol(&ctx(), bad.to_string()).await.expect_err(bad);
        assert!(is_storage_err(&error, &SE::VolumeNotFound), "{bad:?}: {error:#}");
    }
    let outside = d.dir.parent().unwrap().join("escape");
    let _ = api.make_vol(&ctx(), "../escape".to_string()).await;
    assert!(
        !outside.exists(),
        "a traversal name never creates anything outside the drive"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn too_short_volume_names_are_rejected() {
    let d = open_drive("volshort");
    let error = d.api().make_vol(&ctx(), "ab".to_string()).await.unwrap_err();
    assert!(!is_storage_err(&error, &SE::VolumeExists), "{error:#}");
    assert!(!d.path("ab").exists());
}

use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, RenameMove, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions, FileInfoVersions};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_xl_storage::cmd::new_xl_storage_disk_id_check;
use std::sync::atomic::Ordering;

fn cancelled() -> Ctx {
    let context = Ctx::background().child();
    context.cancel();
    context
}

fn opts() -> DeleteVersionOpts {
    DeleteVersionOpts { force_del_marker: false, opts: Default::default() }
}

/// A drive with a `format.json` (its disk info and its counters need one) and the volume [`BUCKET`].
async fn formatted_drive(tag: &str) -> Drive {
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    let formatted = open_formatted(tag, &format_json("disk-a", layout, "SIPMOD+PARITY"), 0, 0, 0).unwrap();
    formatted.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    formatted
}

async fn info_with_metrics(drive: &Drive) -> s3lite_types::cmd::DiskInfo {
    drive.api()
        .disk_info(&ctx(), DiskInfoOptions { metrics: true, ..Default::default() })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disk_info_reports_the_calls_of_the_drive_by_kind_and_the_counters() {
    let drive = formatted_drive("metrics").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "f".into(), b"abc".to_vec()).await.unwrap();
    drive.api().read_all(&ctx(), BUCKET.into(), "f".into()).await.unwrap();
    drive.api().read_all(&ctx(), BUCKET.into(), "f".into()).await.unwrap();

    let info = info_with_metrics(&drive).await;
    assert_eq!(info.metrics.api_calls["ReadAll"], 2);
    assert_eq!(info.metrics.api_calls["WriteAll"], 1);
    assert_eq!(info.metrics.api_calls["MakeVol"], 1);
    assert_eq!(info.metrics.api_calls["ReadParts"], 0, "every kind of call is listed");
    assert!(info.metrics.last_minute["ReadAll"].n >= 2, "the latencies of the last minute are listed too");
    assert_eq!(info.metrics.total_waiting, 0, "no call is in flight");
    assert_eq!((info.metrics.total_errors_timeout, info.metrics.total_errors_availability), (0, 0));

    let plain = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap();
    assert!(plain.metrics.api_calls.is_empty(), "the call metrics are only given when asked for");
    assert_eq!(plain.mount_path, drive.xl.drive_path);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_no_op_disk_info_only_reports_the_counters_of_the_wrapper() {
    let drive = formatted_drive("noopinfo").await;
    let options = DiskInfoOptions { no_op: true, metrics: true, ..Default::default() };
    let info = drive.api().disk_info(&ctx(), options).await.unwrap();
    assert!(info.mount_path.is_empty(), "the drive itself was not asked");
    assert!(info.metrics.api_calls.contains_key("MakeVol"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disk_info_of_a_replaced_drive_is_disk_not_found_and_a_canceled_call_is_refused() {
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    let formatted = open_formatted("infoid", &format_json("disk-a", layout, "SIPMOD+PARITY"), 0, 0, 0).unwrap();
    formatted.disk.set_disk_id("disk-a");
    formatted.api().disk_info(&ctx(), DiskInfoOptions::default()).await.expect("the drive that is remembered answers");
    formatted.disk.set_disk_id("another-disk");
    let error = formatted.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::DiskNotFound), "{error:#}");
    let error = formatted.api().disk_info(&cancelled(), DiskInfoOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("cancel"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_of_a_replaced_drive_never_reaches_the_scanner_and_releases_the_channel() {
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    let host = TestEnv::new();
    let formatted_on = open_formatted_on(&host, "scanid", &format_json("disk-a", layout, "SIPMOD+PARITY"), DrivePosition { pool: 0, set: 0, disk: 0 }).unwrap();
    formatted_on.disk.set_disk_id("another-disk");
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let options = NSScannerOpts {
        updates: Some(sender),
        scan_mode: Default::default(),
        should_sleep: Box::new(|| false),
    };
    let error = formatted_on.api().ns_scanner(&ctx(), DataUsageCache::default(), options).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::DiskNotFound), "{error:#}");
    assert_eq!(host.scans.load(Ordering::SeqCst), 0);
    assert!(receiver.recv().await.is_none(), "the updates channel is closed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_for_another_drive_is_refused_before_it_starts() {
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    let host = TestEnv::new();
    let formatted_on = open_formatted_on(&host, "walkid", &format_json("disk-a", layout, "SIPMOD+PARITY"), DrivePosition { pool: 0, set: 0, disk: 0 }).unwrap();
    let options = WalkDirOptions { disk_id: "disk-b".into(), ..Default::default() };
    let error = formatted_on.api().walk_dir(&ctx(), options, &mut tokio::io::sink()).await.unwrap_err();
    assert!(error.to_string().contains("does not match"), "{error:#}");
    assert_eq!(host.walks.load(Ordering::SeqCst), 0);
    let options = WalkDirOptions { disk_id: "disk-a".into(), ..Default::default() };
    formatted_on.api().walk_dir(&ctx(), options, &mut tokio::io::sink()).await.unwrap();
    assert_eq!(host.walks.load(Ordering::SeqCst), 1, "the drive the caller named is walked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn calls_with_a_canceled_context_are_refused_without_touching_the_drive() {
    let drive = bucket_drive("cancelled").await;
    let context = cancelled();
    for error in [
        drive.api().make_vol(&context, "bucket-b".into()).await.unwrap_err(),
        drive.api().list_vols(&context).await.unwrap_err(),
        drive.api().read_all(&context, BUCKET.into(), "f".into()).await.unwrap_err(),
        drive.api().make_vol_bulk(&context, vec!["bucket-c".into()]).await.unwrap_err(),
        drive.api().delete_bulk(&context, BUCKET.into(), vec!["f".into()]).await.unwrap_err(),
    ] {
        assert!(error.to_string().contains("cancel"), "{error:#}");
    }
    assert!(!drive.path("bucket-b").exists() && !drive.path("bucket-c").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bulk_calls_and_part_renames_go_through_the_wrapper() {
    let drive = bucket_drive("bulkops").await;
    drive.api().make_vol_bulk(&ctx(), vec!["bucket-b".into(), "bucket-c".into()]).await.unwrap();
    assert!(drive.path("bucket-b").is_dir() && drive.path("bucket-c").is_dir());

    for name in ["a", "b", "c"] {
        drive.api().write_all(&ctx(), BUCKET.into(), format!("dir/{name}"), b"x".to_vec()).await.unwrap();
    }
    drive.api().delete_bulk(&ctx(), BUCKET.into(), vec!["dir/a".into(), "dir/b".into()]).await.unwrap();
    assert!(!drive.path("bucket-a/dir/a").exists() && !drive.path("bucket-a/dir/b").exists());
    assert!(drive.path("bucket-a/dir/c").exists());

    drive.api().write_all(&ctx(), ".s3lite.sys/tmp".into(), "upload/part.1".into(), b"data".to_vec()).await.unwrap();
    let mv = RenameMove {
        src: StoragePath::new(".s3lite.sys/tmp", "upload/part.1"),
        dst: StoragePath::new(".s3lite.sys/multipart", "id/part.1"),
    };
    drive.api().rename_part(&ctx(), mv, b"meta".to_vec(), String::new()).await.unwrap();
    assert_eq!(std::fs::read(drive.path(".s3lite.sys/multipart/id/part.1")).unwrap(), b"data");
    assert_eq!(std::fs::read(drive.path(".s3lite.sys/multipart/id/part.1.meta")).unwrap(), b"meta");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn abandoned_data_dirs_and_inline_entries_are_cleaned_and_the_xl_meta_stays() {
    let drive = bucket_drive("abandoned").await;
    let kept = object_version("obj", "", 1_700_000_000);
    rename_in(&drive, "stage-1", "obj", &kept).await.unwrap();
    let stray = new_id();
    std::fs::create_dir_all(drive.path(&format!("bucket-a/obj/{stray}"))).unwrap();
    std::fs::write(drive.path(&format!("bucket-a/obj/{stray}/part.1")), b"x").unwrap();
    std::fs::create_dir_all(drive.path("bucket-a/obj/not-a-uuid")).unwrap();

    drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), "obj".into()).await.unwrap();
    assert!(!drive.path(&format!("bucket-a/obj/{stray}")).exists(), "the data dir the xl.meta does not name is removed");
    assert!(drive.path(&format!("bucket-a/obj/{}/part.1", kept.data_dir)).is_file());
    assert!(drive.path("bucket-a/obj/not-a-uuid").is_dir(), "directories that are no data dirs stay");

    // Nothing to do without a volume or a path, and a plain file is no xl.meta.
    drive.api().clean_abandoned_data(&ctx(), String::new(), "obj".into()).await.unwrap();
    drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), String::new()).await.unwrap();
    std::fs::create_dir_all(drive.path("bucket-a/plain")).unwrap();
    std::fs::write(drive.path("bucket-a/plain/xl.meta"), b"not an xl.meta").unwrap();
    drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), "plain".into()).await.unwrap();
    let error = drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), "missing".into()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cleanup_with_stale_inline_entries_keeps_the_live_version_and_part() {
    use s3lite_types::cmd::XlMetaV2;

    let drive = bucket_drive("abandoned-inline").await;
    let version = object_version("obj", &new_id(), 1_700_000_000);
    rename_in(&drive, "stage-1", "obj", &version).await.unwrap();
    let path = drive.path("bucket-a/obj/xl.meta");
    let stale = new_id();
    let mut meta = XlMetaV2::with_settings(Default::default());
    meta.load(&std::fs::read(&path).unwrap()).unwrap();
    assert!(meta.get_data_dirs().unwrap().contains(&version.data_dir));
    meta.data.replace(&version.data_dir, b"live");
    meta.data.replace(&stale, b"stale");
    std::fs::write(&path, meta.append_to(Vec::new()).unwrap()).unwrap();
    let stray_dir = drive.path(&format!("bucket-a/obj/{stale}"));
    std::fs::create_dir(&stray_dir).unwrap();

    drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), "obj".into()).await.unwrap();

    let mut cleaned = XlMetaV2::with_settings(Default::default());
    cleaned.load(&std::fs::read(&path).unwrap()).unwrap();
    assert!(!stray_dir.exists(), "the directory without a matching version is removed");
    assert_eq!(cleaned.data.find(&version.data_dir), Some(b"live".as_slice()));
    let part = drive.path(&format!("bucket-a/obj/{}/part.1", version.data_dir));
    assert_eq!(std::fs::read(part).unwrap(), vec![7u8; 1000]);
    let stored = get_version(&drive, "obj", &version.version_id).await.unwrap();
    assert_eq!(stored.data_dir, version.data_dir);
    assert_eq!(stored.mod_time, version.mod_time);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_write_and_delete_counters_follow_the_calls_and_survive_a_reopen() {
    let drive = formatted_drive("counters").await;
    assert_eq!(drive.disk.total_writes.load(Ordering::SeqCst), 0);

    rename_in(&drive, "stage-1", "obj", &object_version("obj", "", 1_700_000_000)).await.unwrap();
    assert_eq!(drive.disk.total_writes.load(Ordering::SeqCst), 1, "a committed object is a write");

    let mut marker = object_version("obj", &new_id(), 1_700_000_100);
    marker.deleted = true;
    put_version(&drive, "obj", marker.clone()).await;
    drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "obj"), marker.clone(), opts()).await.unwrap();
    assert_eq!(drive.disk.total_writes.load(Ordering::SeqCst), 2, "a delete marker is a write, not a delete");
    assert_eq!(drive.disk.total_deletes.load(Ordering::SeqCst), 0);

    drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "obj"), object_version("obj", "", 1), opts()).await.unwrap();
    assert_eq!(drive.disk.total_deletes.load(Ordering::SeqCst), 1);

    let undo = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions { undo_write: true, ..Default::default() } };
    put_version(&drive, "again", object_version("again", "", 1)).await;
    drive.api().delete_version(&ctx(), StoragePath::new(BUCKET, "again"), object_version("again", "", 1), undo).await.unwrap();
    assert_eq!(drive.disk.total_writes.load(Ordering::SeqCst), 1, "an undone write takes one write back");

    assert_bulk_delete_counts(&drive).await;

    // The counters are kept in attributes of the format file: a wrapper opened later starts from them.
    let reopened = new_xl_storage_disk_id_check(drive.xl.clone(), false);
    assert_eq!(reopened.total_writes.load(Ordering::SeqCst), 2);
    assert_eq!(reopened.total_deletes.load(Ordering::SeqCst), 2);
}

/// A bulk delete of a delete marker and of an object: the marker is a write, the object a delete.
async fn assert_bulk_delete_counts(drive: &Drive) {
    let mut second_marker = object_version("bulk", &new_id(), 1);
    second_marker.deleted = true;
    put_version(drive, "bulk", second_marker.clone()).await;
    put_version(drive, "bulk2", object_version("bulk2", "", 1)).await;
    let versions = vec![
        FileInfoVersions { volume: BUCKET.into(), name: "bulk".into(), versions: vec![second_marker], ..Default::default() },
        FileInfoVersions { volume: BUCKET.into(), name: "bulk2".into(), versions: vec![object_version("bulk2", "", 1)], ..Default::default() },
    ];
    let errors = drive.api().delete_versions(&ctx(), BUCKET.into(), versions, DeleteOptions::default()).await;
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
    assert_eq!(drive.disk.total_writes.load(Ordering::SeqCst), 2, "the deleted marker of a bulk delete is a write");
    assert_eq!(drive.disk.total_deletes.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_versions_of_the_system_volumes_does_not_count_as_user_writes() {
    let drive = bucket_drive("sysdelete").await;
    let mut file_info = object_version("meta-object", "", 1);
    file_info.volume = ".s3lite.sys/config".to_string();
    drive.api()
        .write_metadata(&ctx(), String::new(), StoragePath::new(".s3lite.sys/config", "meta-object"), file_info.clone())
        .await
        .unwrap();
    drive.api().delete_version(&ctx(), StoragePath::new(".s3lite.sys/config", "meta-object"), file_info.clone(), opts()).await.unwrap();
    let versions = vec![FileInfoVersions { volume: ".s3lite.sys/config".into(), name: "other".into(), versions: vec![file_info], ..Default::default() }];
    drive.api().delete_versions(&ctx(), ".s3lite.sys/config".into(), versions, DeleteOptions::default()).await;
    assert_eq!((drive.disk.total_writes.load(Ordering::SeqCst), drive.disk.total_deletes.load(Ordering::SeqCst)), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wrapper_answers_for_the_drive_below_it_and_closing_stops_its_monitors() {
    let drive = bucket_drive("passthrough").await;
    let api = drive.api();
    assert_eq!(api.string(), drive.xl.drive_path);
    assert!(api.is_local());
    assert_eq!(api.waiting_calls(), 0, "no call is in flight");
    assert_eq!(api.hostname(), drive.xl.hostname());
    assert_eq!(api.endpoint().path, drive.xl.endpoint().path);
    assert_eq!(api.last_conn(), drive.xl.last_conn());
    assert!(api.get_disk_id().is_err(), "an unformatted drive has no ID");
    assert!(drive.disk.clone().as_any_arc().is_some(), "the wrapper can be found by its concrete type");
    api.close().unwrap();
    assert!(drive.disk.disk_ctx.is_cancelled(), "closing ends the monitors of the drive");
}

//! Metadata writes of a first version, reads of odd files, and the rest of the edges of the file operations.
use crate::common::{
    BUCKET, Drive, bucket_drive, ctx, env, get_version, is_storage_err, object_version, open_drive,
    put_version, stage_data,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::storage::{FileSlice, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::{CHECK_PART_UNKNOWN, FileInfo, StorageError as SE};
use s3lite_types::reloc::xl_consts::ReadOptions;
use anyhow::anyhow;
use s3lite_xl_storage::cmd::{read_dir_fn, rename_all};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::atomic::Ordering;
use uuid::Uuid;

fn fresh(object: &str, version_id: &str) -> FileInfo {
    let mut file_info = object_version(object, version_id, 1_700_000_000);
    file_info.fresh = true;
    file_info
}

async fn write_fresh(drive: &Drive, origvolume: &str, volume: &str, object: &str, file_info: FileInfo) -> anyhow::Result<()> {
    drive.api().write_metadata(&ctx(), origvolume.to_string(), StoragePath::new(volume, object), file_info).await
}

fn inline_version(object: &str, version_id: &str) -> FileInfo {
    let mut inline = object_version(object, version_id, 1_700_000_000);
    inline.data_dir = String::new();
    inline.size = 5;
    inline.parts[0].size = 5;
    inline.parts[0].actual_size = 5;
    inline.data = Some(b"hello".to_vec());
    inline
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_write_of_an_object_checks_the_original_volume_and_writes_an_xl_meta() {
    let drive = bucket_drive("freshwrite").await;
    write_fresh(&drive, BUCKET, BUCKET, "obj", fresh("obj", "")).await.unwrap();
    assert!(get_version(&drive, "obj", "").await.is_ok());
    write_fresh(&drive, "", BUCKET, "obj2", fresh("obj2", "")).await.unwrap();
    write_fresh(&drive, ".minio.sys/tmp", BUCKET, "obj3", fresh("obj3", "")).await.unwrap();
    let error = write_fresh(&drive, "ghost-volume", BUCKET, "obj4", fresh("obj4", "")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
    let error = write_fresh(&drive, "../x", BUCKET, "obj5", fresh("obj5", "")).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_write_into_the_multipart_volume_is_synced_and_a_long_name_is_refused() {
    let drive = bucket_drive("freshmultipart").await;
    let mut file_info = fresh("upload", "");
    file_info.volume = ".minio.sys/multipart".to_string();
    write_fresh(&drive, "", ".minio.sys/multipart", "upload", file_info).await.unwrap();
    assert!(drive.path(".minio.sys/multipart/upload/xl.meta").is_file());
    let long = "n".repeat(300);
    let error = write_fresh(&drive, "", BUCKET, &long, object_version(&long, "", 1)).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_null_version_with_inline_data_is_read_with_its_data() {
    let drive = bucket_drive("nullversion").await;
    put_version(&drive, "inline", inline_version("inline", "")).await;
    let options = ReadOptions { read_data: true, ..Default::default() };
    let loc = |object: &str, version_id: &str| VersionLoc { origvolume: String::new(), path: StoragePath::new(BUCKET, object), version_id: version_id.into() };
    let read = drive.api().read_version(&ctx(), loc("inline", ""), options.clone()).await.unwrap();
    assert_eq!(read.data, Some(b"hello".to_vec()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_is_shorter_than_it_says_is_an_error_not_a_short_read() {
    // The files of /sys report a size of one page and hold a few bytes.
    let source = std::path::Path::new("/sys/devices/system/cpu/online");
    if !source.exists() {
        return;
    }
    let drive = bucket_drive("shortfile").await;
    std::os::unix::fs::symlink(source, drive.path("bucket-a/online")).unwrap();
    let error = drive.api().read_all(&ctx(), BUCKET.into(), "online".into()).await.unwrap_err();
    let text = format!("{error:#}").to_lowercase();
    assert!(text.contains("end of file") || text.contains("fill whole buffer"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verifying_a_part_that_cannot_be_opened_for_a_reason_unknown_to_the_drive_is_unknown() {
    let drive = bucket_drive("verifyloop").await;
    let file_info = object_version("obj", "", 1_700_000_000);
    let dir = drive.path(&format!("bucket-a/obj/{}", file_info.data_dir));
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(dir.join("part.1"), dir.join("part.1")).unwrap();
    let results = drive.api().verify_file(&ctx(), BUCKET.into(), "obj".into(), file_info).await.unwrap().results;
    assert_eq!(results, vec![CHECK_PART_UNKNOWN]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cleanup_of_abandoned_data_writes_the_xl_meta_of_an_object_with_inline_data_back() {
    // Pinned (Go parity): the stale inline entries are dropped from a copy and the bytes that were read are written back.
    let drive = bucket_drive("abandonedinline").await;
    let mut inline = inline_version("obj", &Uuid::new_v4().to_string());
    inline.set_inline_data();
    put_version(&drive, "obj", inline).await;
    let before = std::fs::read(drive.path("bucket-a/obj/xl.meta")).unwrap();
    drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), "obj".into()).await.unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/obj/xl.meta")).unwrap(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rename_into_a_system_volume_is_no_user_write() {
    let drive = bucket_drive("sysrename").await;
    let file_info = object_version("cfg", "", 1_700_000_000);
    stage_data(&drive, "stage-1", &file_info, &[1u8; 10]).await;
    let mv = RenameMove { src: StoragePath::new(".minio.sys/tmp", "stage-1"), dst: StoragePath::new(".minio.sys/config", "cfg") };
    drive.api().rename_data(&ctx(), mv, file_info, Default::default()).await.unwrap();
    assert_eq!(drive.disk.total_writes.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renaming_directories_without_the_slash_that_marks_them_follows_the_os() {
    let drive = bucket_drive("renamenoslash").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "src/f".into(), b"x".to_vec()).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "dst/g".into(), b"x".to_vec()).await.unwrap();
    drive.api().write_all(&ctx(), BUCKET.into(), "file".into(), b"x".to_vec()).await.unwrap();
    let mv = |src: &str, dst: &str| RenameMove { src: StoragePath::new(BUCKET, src), dst: StoragePath::new(BUCKET, dst) };
    for (src, dst) in [("src", "dst"), ("src", "file")] {
        let error = drive.api().rename_file(&ctx(), mv(src, dst)).await.unwrap_err();
        assert!(is_storage_err(&error, &SE::FileAccessDenied), "{src} -> {dst}: {error:#}");
    }
    // The destination of a directory rename is below a file: it cannot be looked at.
    let error = drive.api().rename_file(&ctx(), mv("src/", "file/below/")).await.unwrap_err();
    assert!(format!("{error:#}").to_lowercase().contains("not a directory"), "{error:#}");
}

#[test]
fn the_os_helpers_refuse_empty_and_special_paths() {
    let error = rename_all(env(), "", "x", "").unwrap_err();
    assert!(error.to_string().to_lowercase().contains("invalid"), "{error:#}");
    let error = rename_all(env(), "x", "", "").unwrap_err();
    assert!(error.to_string().to_lowercase().contains("invalid"), "{error:#}");
    let error = rename_all(env(), ".", "x", "").unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
}

#[test]
fn a_callback_that_fails_does_not_stop_the_walk_and_a_name_the_os_refuses_fails_it() {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-walkfail-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("a"), b"x").unwrap();
    std::fs::write(directory.join("b"), b"x").unwrap();
    let mut seen = 0;
    read_dir_fn(env(), directory.to_str().unwrap(), |_, _| {
        seen += 1;
        Err(anyhow::anyhow!("callback failure"))
    })
    .unwrap();
    assert_eq!(seen, 2, "only DoneForNow ends the walk");
    std::os::unix::fs::symlink("n".repeat(300), directory.join("toolong")).unwrap();
    let error = read_dir_fn(env(), directory.to_str().unwrap(), |_, _| Ok(())).unwrap_err();
    assert!(format!("{error:#}").to_lowercase().contains("too long"), "{error:#}");
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn other_files_of_the_meta_volume_are_written_like_any_file() {
    let drive = bucket_drive("metawrite").await;
    drive.api().write_all(&ctx(), ".minio.sys".into(), "other.json".into(), b"x".to_vec()).await.unwrap();
    assert_eq!(std::fs::read(drive.path(".minio.sys/other.json")).unwrap(), b"x");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_healing_tracker_that_is_a_directory_means_not_healing() {
    let drive = open_drive("healdir");
    std::fs::create_dir_all(drive.path(&format!(".minio.sys/buckets/{}", s3lite_ports::cmd::healing_tracker::HEALING_TRACKER_FILENAME))).unwrap();
    assert!(drive.xl.healing().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_range_past_the_end_of_a_file_is_an_error() {
    let drive = bucket_drive("rangeend").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "f".into(), vec![1u8; 10]).await.unwrap();
    let mut buffer = [0u8; 4];
    let error = drive
        .api()
        .read_file(&ctx(), StoragePath::new(BUCKET, "f"), FileSlice { offset: 50, buf: &mut buffer }, None)
        .await
        .unwrap_err();
    let text = format!("{error:#}").to_lowercase();
    assert!(text.contains("end of file") || text.contains("fill"), "{text}");
}

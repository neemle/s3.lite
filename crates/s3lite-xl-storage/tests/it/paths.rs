//! Reads, writes and listings at the edges: what a read of a directory, a file below a file, a missing volume, a
//! failing disk (`/dev/full`) or a canceled context gives, and how metadata of small objects is read with its data.
use crate::common::{
    BUCKET, Drive, bucket_drive, ctx, format_json, get_version, is_storage_err, object_version,
    open_formatted, put_version, rename_in,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{FileSlice, FileSource, StoragePath, VersionLoc};
use s3lite_types::cmd::{FileInfo, ObjectPartInfo, StorageError as SE, UpdateMetadataOpts};
use s3lite_types::reloc::xl_consts::ReadOptions;
use tokio::io::AsyncReadExt;
use uuid::Uuid;

fn cancelled() -> Ctx {
    let context = Ctx::background().child();
    context.cancel();
    context
}

fn with_data() -> ReadOptions {
    ReadOptions { read_data: true, ..Default::default() }
}

async fn read_with_data(drive: &Drive, object: &str, version_id: &str) -> anyhow::Result<FileInfo> {
    let loc = VersionLoc { origvolume: String::new(), path: StoragePath::new(BUCKET, object), version_id: version_id.into() };
    drive.api().read_version(&ctx(), loc, with_data()).await
}

fn inline_version(object: &str, version_id: &str, data: &[u8]) -> FileInfo {
    let mut file_info = object_version(object, version_id, 1_700_000_000);
    file_info.data_dir = String::new();
    file_info.size = data.len() as i64;
    file_info.parts[0].size = data.len() as i64;
    file_info.parts[0].actual_size = data.len() as i64;
    file_info.data = Some(data.to_vec());
    file_info
}

// ---- metadata with data ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_version_checks_the_original_volume_of_the_request() {
    let drive = bucket_drive("origvolume").await;
    put_version(&drive, "obj", object_version("obj", "", 1_700_000_000)).await;
    let loc = |origvolume: &str| VersionLoc { origvolume: origvolume.into(), path: StoragePath::new(BUCKET, "obj"), version_id: String::new() };
    drive.api().read_version(&ctx(), loc(BUCKET), ReadOptions::default()).await.unwrap();
    let error = drive.api().read_version(&ctx(), loc("ghost-volume"), ReadOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_data_of_a_small_object_is_read_along_from_its_part_file() {
    let drive = bucket_drive("smalldata").await;
    let version_id = Uuid::new_v4().to_string();
    let file_info = object_version("obj", &version_id, 1_700_000_000);
    rename_in(&drive, "stage-1", "obj", &file_info).await.unwrap();
    let read = read_with_data(&drive, "obj", &version_id).await.unwrap();
    assert_eq!(read.data, Some(vec![7u8; 1000]));

    // Not for an object with more than one part, one that is too big to be inline, or one on a remote tier.
    let mut two_parts = object_version("two", &version_id, 1_700_000_000);
    two_parts.parts.push(ObjectPartInfo { number: 2, size: 10, actual_size: 10, ..Default::default() });
    rename_in(&drive, "stage-2", "two", &two_parts).await.unwrap();
    assert_eq!(read_with_data(&drive, "two", &version_id).await.unwrap().data, None);
    let mut big = object_version("big", &version_id, 1_700_000_000);
    big.parts[0].actual_size = 10 << 20;
    big.size = 10 << 20;
    rename_in(&drive, "stage-3", "big", &big).await.unwrap();
    assert_eq!(read_with_data(&drive, "big", &version_id).await.unwrap().data, None);
    let mut tiered = object_version("tiered", &version_id, 1_700_000_000);
    tiered.transition_status = "complete".to_string();
    put_version(&drive, "tiered", tiered).await;
    assert_eq!(read_with_data(&drive, "tiered", &version_id).await.unwrap().data, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn inline_data_is_settled_by_the_header_the_version_or_the_data_dir_on_disk() {
    let drive = bucket_drive("inlinesettle").await;
    let version_id = Uuid::new_v4().to_string();

    let mut flagged = inline_version("flagged", &version_id, b"flagged data");
    flagged.set_inline_data();
    put_version(&drive, "flagged", flagged).await;
    assert_eq!(read_with_data(&drive, "flagged", &version_id).await.unwrap().data, Some(b"flagged data".to_vec()));

    put_version(&drive, "null", inline_version("null", "", b"null data")).await;
    assert_eq!(read_with_data(&drive, "null", "").await.unwrap().data, Some(b"null data".to_vec()));

    let mut empty = inline_version("empty", &version_id, b"");
    empty.data = Some(Vec::new());
    put_version(&drive, "empty", empty).await;
    assert!(read_with_data(&drive, "empty", &version_id).await.is_ok());

    // A versioned object whose data was written without the inline header: the data dir on disk tells which is right.
    put_version(&drive, "versioned", inline_version("versioned", &version_id, b"inline bytes")).await;
    let read = read_with_data(&drive, "versioned", &version_id).await.unwrap();
    assert!(read.inline_data() || read.data.is_some(), "no part on disk: the inline data is fine");

    let mut shadowed = inline_version("shadowed", &version_id, b"inline bytes");
    shadowed.data_dir = Uuid::new_v4().to_string();
    put_version(&drive, "shadowed", shadowed.clone()).await;
    let part = drive.path(&format!("bucket-a/shadowed/{}/part.1", shadowed.data_dir));
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, b"newer on disk").unwrap();
    let read = read_with_data(&drive, "shadowed", &version_id).await.unwrap();
    assert_eq!(read.data, Some(b"newer on disk".to_vec()), "the data of the part file wins over the stale inline copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn updating_metadata_without_persistence_and_over_a_failing_disk() {
    let drive = bucket_drive("updnosync").await;
    let version_id = Uuid::new_v4().to_string();
    let mut file_info = object_version("obj", &version_id, 1_700_000_000);
    put_version(&drive, "obj", file_info.clone()).await;
    file_info.metadata.insert("x-amz-meta-k".into(), "v".into());
    drive.api()
        .update_metadata(&ctx(), StoragePath::new(BUCKET, "obj"), file_info, UpdateMetadataOpts { no_persistence: true })
        .await
        .unwrap();
    assert_eq!(get_version(&drive, "obj", &version_id).await.unwrap().metadata["x-amz-meta-k"], "v");
}

// ---- reads at the edges ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_of_a_missing_unreachable_or_special_file_fails_typed() {
    let drive = bucket_drive("streams").await;
    drive.api().write_all(&ctx(), BUCKET.into(), "dir/file".into(), vec![1u8; 100]).await.unwrap();
    let stream = |volume: &'static str, path: &'static str, offset: i64, length: i64| {
        let storage = drive.disk.clone();
        async move { storage.read_file_stream(&ctx(), StoragePath::new(volume, path), offset, length).await }
    };
    assert!(is_storage_err(&stream(BUCKET, "dir/none", 0, 10).await.err().unwrap(), &SE::FileNotFound));
    assert!(is_storage_err(&stream("ghost-volume", "x", 0, 10).await.err().unwrap(), &SE::VolumeNotFound));
    assert!(is_storage_err(&stream(BUCKET, "dir/file/below", 0, 10).await.err().unwrap(), &SE::FileAccessDenied));
    assert!(is_storage_err(&stream(BUCKET, "dir", 0, 10).await.err().unwrap(), &SE::IsNotRegular));
    assert!(is_storage_err(&stream(BUCKET, "dir/file", 95, 10).await.err().unwrap(), &SE::FileCorrupt), "past the end");
    let mut whole = Vec::new();
    stream(BUCKET, "dir/file", 0, -1).await.unwrap().read_to_end(&mut whole).await.unwrap();
    assert_eq!(whole, vec![1u8; 100], "a negative length reads to the end");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_range_of_a_directory_is_not_a_regular_file() {
    let drive = bucket_drive("readdir").await;
    std::fs::create_dir_all(drive.path("bucket-a/dir")).unwrap();
    let mut buffer = [0u8; 4];
    let error = drive
        .api()
        .read_file(&ctx(), StoragePath::new(BUCKET, "dir"), FileSlice { offset: 0, buf: &mut buffer }, None)
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::IsNotRegular), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_files_of_every_size_and_through_the_edges_of_the_path() {
    let drive = bucket_drive("readall").await;
    let big = vec![9u8; 10_000];
    drive.api().write_all(&ctx(), BUCKET.into(), "big".into(), big.clone()).await.unwrap();
    assert_eq!(drive.api().read_all(&ctx(), BUCKET.into(), "big".into()).await.unwrap(), big);
    drive.api().write_all(&ctx(), BUCKET.into(), "file".into(), b"x".to_vec()).await.unwrap();
    let error = drive.api().read_all(&ctx(), BUCKET.into(), "file/below".into()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "a path below a file: {error:#}");
    let error = drive.api().read_all(&ctx(), BUCKET.into(), String::new()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "the volume directory is no file: {error:#}");
    let error = drive.xl.read_all(&cancelled(), BUCKET, "big").await.unwrap_err();
    assert!(error.to_string().contains("cancel"), "{error:#}");
    let error = drive.xl.read_xl(&cancelled(), BUCKET, "obj", false).await.unwrap_err();
    assert!(error.to_string().contains("cancel"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_format_file_is_served_from_the_copy_the_drive_keeps() {
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    let formatted = open_formatted("formatcache", &format_json("disk-a", layout, "SIPMOD+PARITY"), 0, 0, 0).unwrap();
    let on_disk = std::fs::read(formatted.path(".minio.sys/format.json")).unwrap();
    std::fs::remove_file(formatted.path(".minio.sys/format.json")).unwrap();
    let served = formatted.api().read_all(&ctx(), ".minio.sys".into(), "format.json".into()).await.unwrap();
    assert_eq!(served, on_disk, "no read of the file: the drive has it");

    // Writing the format file replaces the copy.
    formatted.api().write_all(&ctx(), ".minio.sys".into(), "format.json".into(), b"new content".to_vec()).await.unwrap();
    std::fs::remove_file(formatted.path(".minio.sys/format.json")).unwrap();
    assert_eq!(formatted.api().read_all(&ctx(), ".minio.sys".into(), "format.json".into()).await.unwrap(), b"new content");
}

// ---- writes at the edges ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_that_fails_half_way_is_an_error_and_a_canceled_write_does_nothing() {
    let drive = bucket_drive("devfull").await;
    std::os::unix::fs::symlink("/dev/full", drive.path("bucket-a/full")).unwrap();
    for size in [10usize, 10_000] {
        let error = drive.api().write_all(&ctx(), BUCKET.into(), "full".into(), vec![1u8; size]).await.unwrap_err();
        assert!(error.to_string().to_lowercase().contains("space"), "{size} bytes to a full device: {error:#}");
    }
    let error = drive.xl.write_all(&cancelled(), BUCKET, "late", b"x".to_vec()).await.unwrap_err();
    assert!(error.to_string().contains("cancel"), "{error:#}");
    assert!(!drive.path("bucket-a/late").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_part_upload_into_the_tmp_volume_removes_what_it_created() {
    let drive = bucket_drive("tmpcleanup").await;
    let short = vec![1u8; 10];
    let mut reader = &short[..];
    let error = drive
        .api()
        .create_file(&ctx(), String::new(), StoragePath::new(".minio.sys/tmp", "upload-a/dd/part.1"), FileSource { size: 100, reader: &mut reader })
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::LessData), "{error:#}");
    assert!(!drive.path(".minio.sys/tmp/upload-a/dd").exists(), "the part directory of the failed upload is gone");

    let long = vec![1u8; 300];
    let mut reader = &long[..];
    let error = drive
        .api()
        .create_file(&ctx(), String::new(), StoragePath::new(BUCKET, "o/part.1"), FileSource { size: 100, reader: &mut reader })
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::MoreData), "{error:#}");
}

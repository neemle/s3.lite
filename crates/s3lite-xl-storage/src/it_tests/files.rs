//! Files: WriteAll / ReadAll / AppendFile / CreateFile / ReadFile / ReadFileStream / ListDir / RenameFile / Delete /
//! StatInfoFile, with the bytes checked on the filesystem.
use crate::it_tests::common::*;
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StoragePath};
use s3lite_types::cmd::{DeleteOptions, StorageError as SE};
use tokio::io::AsyncReadExt;

async fn drive_with_volume(tag: &str) -> Drive {
    let drive = open_drive(tag);
    drive.api().make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    drive
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_all_and_read_all_round_trip_through_the_filesystem() {
    let drive = drive_with_volume("wall").await;
    let api = drive.api();
    api.write_all(
        &ctx(),
        "bucket-a".into(),
        "dir/sub/file.bin".into(),
        b"hello drive".to_vec(),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(drive.path("bucket-a/dir/sub/file.bin")).unwrap(),
        b"hello drive"
    );
    let back = api
        .read_all(&ctx(), "bucket-a".into(), "dir/sub/file.bin".into())
        .await
        .unwrap();
    assert_eq!(back, b"hello drive");

    // Overwrite replaces the content, it does not append.
    api.write_all(&ctx(), "bucket-a".into(), "dir/sub/file.bin".into(), b"x".to_vec())
        .await
        .unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/dir/sub/file.bin")).unwrap(), b"x");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_format_without_cached_bytes_reads_the_file_on_disk() {
    let drive = open_drive("format-read");
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    let format = format_json("disk-a", layout, "SIPMOD+PARITY");
    std::fs::write(drive.path(".minio.sys/format.json"), &format).unwrap();

    let bytes = drive.xl.read_all(&ctx(), ".minio.sys", "format.json").await.unwrap();
    assert_eq!(bytes, format.as_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_missing_file_or_volume_reports_the_typed_error() {
    let drive = drive_with_volume("rmiss").await;
    let api = drive.api();
    let error = api.read_all(&ctx(), "bucket-a".into(), "nope".into()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
    let error = api
        .read_all(&ctx(), "no-such-volume".into(), "nope".into())
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn append_file_creates_then_extends() {
    let drive = drive_with_volume("append").await;
    let api = drive.api();
    api.append_file(&ctx(), "bucket-a".into(), "log/part".into(), b"abc".to_vec())
        .await
        .unwrap();
    api.append_file(&ctx(), "bucket-a".into(), "log/part".into(), b"def".to_vec())
        .await
        .unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/log/part")).unwrap(), b"abcdef");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_file_writes_the_declared_bytes_and_never_overwrites() {
    let drive = drive_with_volume("create").await;
    let api = drive.api();
    let data = vec![7u8; 100_000];
    let mut rd = &data[..];
    let source = FileSource {
        size: data.len() as i64,
        reader: &mut rd,
    };
    api.create_file(&ctx(), String::new(), StoragePath::new("bucket-a", "o/part.1"), source)
        .await
        .unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/o/part.1")).unwrap(), data);

    let mut rd2 = &data[..10];
    let src2 = FileSource {
        size: 10,
        reader: &mut rd2,
    };
    let file = api
        .create_file(&ctx(), String::new(), StoragePath::new("bucket-a", "o/part.1"), src2)
        .await;
    assert!(file.is_err(), "a part file is created exclusively");
    assert_eq!(
        std::fs::read(drive.path("bucket-a/o/part.1")).unwrap(),
        data,
        "the existing file is untouched"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_file_with_short_input_fails() {
    let drive = drive_with_volume("short").await;
    let data = vec![1u8; 10];
    let mut rd = &data[..];
    let source = FileSource {
        size: 1000,
        reader: &mut rd,
    };
    let file = drive
        .api()
        .create_file(&ctx(), String::new(), StoragePath::new("bucket-a", "o/part.1"), source)
        .await;
    assert!(file.is_err(), "10 bytes cannot satisfy a declared size of 1000");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_short_staged_file_is_removed_with_its_upload_directory() {
    let drive = open_drive("short-staging");
    let mut data = &b"incomplete"[..];
    let source = FileSource { size: 1000, reader: &mut data };
    let staging = ".minio.sys/tmp";
    let location = StoragePath::new(staging, "upload/part.1");

    let error = drive.api().create_file(&ctx(), String::new(), location, source).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::LessData), "{error:#}");
    assert!(!drive.path(".minio.sys/tmp/upload").exists());
    assert!(drive.path(staging).is_dir());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_file_and_read_file_stream_honour_offsets() {
    let drive = drive_with_volume("readoff").await;
    let api = drive.api();
    let data: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    api.write_all(&ctx(), "bucket-a".into(), "f".into(), data.clone())
        .await
        .unwrap();

    let mut buffer = vec![0u8; 300];
    let slice = FileSlice {
        offset: 1000,
        buf: &mut buffer,
    };
    let n = api
        .read_file(&ctx(), StoragePath::new("bucket-a", "f"), slice, None)
        .await
        .unwrap();
    assert_eq!(n, 300);
    assert_eq!(buffer, data[1000..1300]);

    let mut state = api
        .read_file_stream(&ctx(), StoragePath::new("bucket-a", "f"), 4000, 500)
        .await
        .unwrap();
    let mut got = Vec::new();
    state.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, data[4000..4500]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_dir_marks_directories_with_a_trailing_slash() {
    let drive = drive_with_volume("listdir").await;
    let api = drive.api();
    api.write_all(&ctx(), "bucket-a".into(), "top/file1".into(), b"1".to_vec())
        .await
        .unwrap();
    api.write_all(&ctx(), "bucket-a".into(), "top/sub/file2".into(), b"2".to_vec())
        .await
        .unwrap();
    let mut names = api
        .list_dir(&ctx(), String::new(), StoragePath::new("bucket-a", "top"), -1)
        .await
        .unwrap();
    names.sort();
    assert_eq!(names, vec!["file1".to_string(), "sub/".to_string()]);
    let one = api
        .list_dir(&ctx(), String::new(), StoragePath::new("bucket-a", "top"), 1)
        .await
        .unwrap();
    assert_eq!(one.len(), 1, "count limits the listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_dir_requires_a_named_original_volume_to_exist() {
    let drive = drive_with_volume("list-orig-volume").await;
    std::fs::create_dir(drive.path("bucket-a/top")).unwrap();
    let location = StoragePath::new("bucket-a", "top");
    let names = drive.api().list_dir(&ctx(), "bucket-a".into(), location.clone(), -1).await.unwrap();
    assert!(names.is_empty());

    let error = drive.api().list_dir(&ctx(), "missing-volume".into(), location, -1).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::VolumeNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rename_file_moves_content_and_creates_parents() {
    let drive = drive_with_volume("rename").await;
    let api = drive.api();
    api.write_all(&ctx(), "bucket-a".into(), "src/f".into(), b"payload".to_vec())
        .await
        .unwrap();
    let mv = RenameMove {
        src: StoragePath::new("bucket-a", "src/f"),
        dst: StoragePath::new("bucket-a", "deep/er/dst"),
    };
    api.rename_file(&ctx(), mv).await.unwrap();
    assert!(!drive.path("bucket-a/src/f").exists());
    assert_eq!(std::fs::read(drive.path("bucket-a/deep/er/dst")).unwrap(), b"payload");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_removes_a_file_and_recursive_delete_a_tree() {
    let drive = drive_with_volume("delete").await;
    let api = drive.api();
    api.write_all(&ctx(), "bucket-a".into(), "t/a".into(), b"a".to_vec())
        .await
        .unwrap();
    api.write_all(&ctx(), "bucket-a".into(), "t/b/c".into(), b"c".to_vec())
        .await
        .unwrap();
    api.delete(&ctx(), "bucket-a".into(), "t/a".into(), DeleteOptions::default())
        .await
        .unwrap();
    assert!(!drive.path("bucket-a/t/a").exists());
    let mut delete_options = DeleteOptions::default();
    delete_options.recursive = true;
    delete_options.immediate = true;
    api.delete(&ctx(), "bucket-a".into(), "t".into(), delete_options).await.unwrap();
    assert!(
        !drive.path("bucket-a/t").exists(),
        "the tree is gone (moved to trash or purged)"
    );
    let error = api
        .read_all(&ctx(), "bucket-a".into(), "t/b/c".into())
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stat_info_file_reports_size_and_name() {
    let drive = drive_with_volume("stat").await;
    let api = drive.api();
    api.write_all(&ctx(), "bucket-a".into(), "s/file".into(), vec![0u8; 321])
        .await
        .unwrap();
    let state = api
        .stat_info_file(&ctx(), "bucket-a".into(), "s/file".into(), false)
        .await
        .unwrap();
    assert_eq!(state.len(), 1);
    assert_eq!(state[0].size, 321);
    assert!(state[0].name.ends_with("file"), "{}", state[0].name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paths_with_overlong_segments_are_refused() {
    let drive = drive_with_volume("longname").await;
    let long = "x".repeat(300);
    let error = drive
        .api()
        .write_all(&ctx(), "bucket-a".into(), long, b"1".to_vec())
        .await
        .unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

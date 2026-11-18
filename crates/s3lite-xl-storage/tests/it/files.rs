//! Files: WriteAll / ReadAll / AppendFile / CreateFile / ReadFile / ReadFileStream / ListDir / RenameFile / Delete /
//! StatInfoFile, with the bytes checked on the filesystem.
use crate::common::*;
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StoragePath};
use s3lite_types::cmd::{DeleteOptions, StorageError as SE};
use tokio::io::AsyncReadExt;

async fn drive_with_volume(tag: &str) -> Drive {
    let d = open_drive(tag);
    d.api().make_vol(&ctx(), "bucket-a".to_string()).await.unwrap();
    d
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_all_and_read_all_round_trip_through_the_filesystem() {
    let d = drive_with_volume("wall").await;
    let api = d.api();
    api.write_all(
        &ctx(),
        "bucket-a".into(),
        "dir/sub/file.bin".into(),
        b"hello drive".to_vec(),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(d.path("bucket-a/dir/sub/file.bin")).unwrap(),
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
    assert_eq!(std::fs::read(d.path("bucket-a/dir/sub/file.bin")).unwrap(), b"x");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_missing_file_or_volume_reports_the_typed_error() {
    let d = drive_with_volume("rmiss").await;
    let api = d.api();
    let err = api.read_all(&ctx(), "bucket-a".into(), "nope".into()).await.unwrap_err();
    assert!(is_storage_err(&err, &SE::FileNotFound), "{err:#}");
    let err = api
        .read_all(&ctx(), "no-such-volume".into(), "nope".into())
        .await
        .unwrap_err();
    assert!(is_storage_err(&err, &SE::VolumeNotFound), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn append_file_creates_then_extends() {
    let d = drive_with_volume("append").await;
    let api = d.api();
    api.append_file(&ctx(), "bucket-a".into(), "log/part".into(), b"abc".to_vec())
        .await
        .unwrap();
    api.append_file(&ctx(), "bucket-a".into(), "log/part".into(), b"def".to_vec())
        .await
        .unwrap();
    assert_eq!(std::fs::read(d.path("bucket-a/log/part")).unwrap(), b"abcdef");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_file_writes_the_declared_bytes_and_never_overwrites() {
    let d = drive_with_volume("create").await;
    let api = d.api();
    let data = vec![7u8; 100_000];
    let mut rd = &data[..];
    let src = FileSource {
        size: data.len() as i64,
        reader: &mut rd,
    };
    api.create_file(&ctx(), String::new(), StoragePath::new("bucket-a", "o/part.1"), src)
        .await
        .unwrap();
    assert_eq!(std::fs::read(d.path("bucket-a/o/part.1")).unwrap(), data);

    let mut rd2 = &data[..10];
    let src2 = FileSource {
        size: 10,
        reader: &mut rd2,
    };
    let r = api
        .create_file(&ctx(), String::new(), StoragePath::new("bucket-a", "o/part.1"), src2)
        .await;
    assert!(r.is_err(), "a part file is created exclusively");
    assert_eq!(
        std::fs::read(d.path("bucket-a/o/part.1")).unwrap(),
        data,
        "the existing file is untouched"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_file_with_short_input_fails() {
    let d = drive_with_volume("short").await;
    let data = vec![1u8; 10];
    let mut rd = &data[..];
    let src = FileSource {
        size: 1000,
        reader: &mut rd,
    };
    let r = d
        .api()
        .create_file(&ctx(), String::new(), StoragePath::new("bucket-a", "o/part.1"), src)
        .await;
    assert!(r.is_err(), "10 bytes cannot satisfy a declared size of 1000");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_file_and_read_file_stream_honour_offsets() {
    let d = drive_with_volume("readoff").await;
    let api = d.api();
    let data: Vec<u8> = (0..=255u8).cycle().take(5000).collect();
    api.write_all(&ctx(), "bucket-a".into(), "f".into(), data.clone())
        .await
        .unwrap();

    let mut buf = vec![0u8; 300];
    let slice = FileSlice {
        offset: 1000,
        buf: &mut buf,
    };
    let n = api
        .read_file(&ctx(), StoragePath::new("bucket-a", "f"), slice, None)
        .await
        .unwrap();
    assert_eq!(n, 300);
    assert_eq!(buf, data[1000..1300]);

    let mut st = api
        .read_file_stream(&ctx(), StoragePath::new("bucket-a", "f"), 4000, 500)
        .await
        .unwrap();
    let mut got = Vec::new();
    st.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, data[4000..4500]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_dir_marks_directories_with_a_trailing_slash() {
    let d = drive_with_volume("listdir").await;
    let api = d.api();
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
async fn rename_file_moves_content_and_creates_parents() {
    let d = drive_with_volume("rename").await;
    let api = d.api();
    api.write_all(&ctx(), "bucket-a".into(), "src/f".into(), b"payload".to_vec())
        .await
        .unwrap();
    let mv = RenameMove {
        src: StoragePath::new("bucket-a", "src/f"),
        dst: StoragePath::new("bucket-a", "deep/er/dst"),
    };
    api.rename_file(&ctx(), mv).await.unwrap();
    assert!(!d.path("bucket-a/src/f").exists());
    assert_eq!(std::fs::read(d.path("bucket-a/deep/er/dst")).unwrap(), b"payload");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_removes_a_file_and_recursive_delete_a_tree() {
    let d = drive_with_volume("delete").await;
    let api = d.api();
    api.write_all(&ctx(), "bucket-a".into(), "t/a".into(), b"a".to_vec())
        .await
        .unwrap();
    api.write_all(&ctx(), "bucket-a".into(), "t/b/c".into(), b"c".to_vec())
        .await
        .unwrap();
    api.delete(&ctx(), "bucket-a".into(), "t/a".into(), DeleteOptions::default())
        .await
        .unwrap();
    assert!(!d.path("bucket-a/t/a").exists());
    let mut o = DeleteOptions::default();
    o.recursive = true;
    o.immediate = true;
    api.delete(&ctx(), "bucket-a".into(), "t".into(), o).await.unwrap();
    assert!(
        !d.path("bucket-a/t").exists(),
        "the tree is gone (moved to trash or purged)"
    );
    let err = api
        .read_all(&ctx(), "bucket-a".into(), "t/b/c".into())
        .await
        .unwrap_err();
    assert!(is_storage_err(&err, &SE::FileNotFound), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stat_info_file_reports_size_and_name() {
    let d = drive_with_volume("stat").await;
    let api = d.api();
    api.write_all(&ctx(), "bucket-a".into(), "s/file".into(), vec![0u8; 321])
        .await
        .unwrap();
    let st = api
        .stat_info_file(&ctx(), "bucket-a".into(), "s/file".into(), false)
        .await
        .unwrap();
    assert_eq!(st.len(), 1);
    assert_eq!(st[0].size, 321);
    assert!(st[0].name.ends_with("file"), "{}", st[0].name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paths_with_overlong_segments_are_refused() {
    let d = drive_with_volume("longname").await;
    let long = "x".repeat(300);
    let err = d
        .api()
        .write_all(&ctx(), "bucket-a".into(), long, b"1".to_vec())
        .await
        .unwrap_err();
    assert!(is_storage_err(&err, &SE::FileNameTooLong), "{err:#}");
}

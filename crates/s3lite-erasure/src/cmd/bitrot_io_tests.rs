use super::{
    ShardFileSpec, ShardIo, ShardReadSpec, close_bitrot_readers, new_bitrot_reader, new_bitrot_writer,
    new_streaming_bitrot_writer_buffer,
};
use crate::drive_tests::MemoryDrive;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{DEFAULT_BITROT_ALGORITHM, HIGHWAY_HASH256_S, SHA256};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_shard_writer_persists_a_full_block_and_its_short_tail() {
    let ctx = Ctx::background();
    let disk = Arc::new(MemoryDrive::default());
    let file = ShardFileSpec {
        origvolume: "bucket",
        volume: "bucket",
        file_path: "object/part.1",
        length: 5,
        shard_size: 3,
    };
    let mut writer = new_bitrot_writer(disk.clone(), &file, ShardIo::standalone(Duration::from_secs(10)));
    writer.write(b"abc").await.unwrap();
    writer.write(b"de").await.unwrap();
    writer.close().await.unwrap();

    let stored = disk
        .read_all(&ctx, "bucket".into(), "object/part.1".into())
        .await
        .unwrap();
    assert_eq!(stored.len(), 5 + 2 * DEFAULT_BITROT_ALGORITHM.new().size());
    let spec = ShardReadSpec {
        volume: "bucket",
        file_path: "object/part.1",
        till_offset: 5,
        algo: HIGHWAY_HASH256_S,
        shard_size: 3,
    };
    let mut readers = [
        Some(new_bitrot_reader(disk.clone(), Vec::new(), &spec, Vec::new())),
        None,
    ];
    let reader = readers[0].as_mut().unwrap();
    let mut head = [0; 3];
    assert_eq!(reader.read_at(&mut head, 0).await.unwrap(), 3);
    assert_eq!(&head, b"abc");
    let mut tail = [0; 2];
    assert_eq!(reader.read_at(&mut tail, 3).await.unwrap(), 2);
    assert_eq!(&tail, b"de");

    close_bitrot_readers(&mut readers).await;
    let reader = readers[0].as_mut().unwrap();
    assert_eq!(reader.read_at(&mut head, 0).await.unwrap(), 3);
    assert_eq!(&head, b"abc");

    let spec = ShardReadSpec { till_offset: 3, ..spec };
    let mut reader = new_bitrot_reader(disk, Vec::new(), &spec, Vec::new());
    let error = reader.read_at(&mut head, 3).await.unwrap_err();
    assert!(s3lite_errkit::is_unexpected_eof(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_or_abandoned_write_releases_the_drive_without_saving_a_partial_shard() {
    let ctx = Ctx::background();
    let file = ShardFileSpec {
        origvolume: "bucket",
        volume: "bucket",
        file_path: "object/part.1",
        length: -1,
        shard_size: 3,
    };
    let timeout = Duration::from_secs(10);
    let disk = Arc::new(MemoryDrive::default());
    let mut writer = new_bitrot_writer(disk.clone(), &file, ShardIo::standalone(timeout));
    writer.write(b"abc").await.unwrap();
    assert!(writer.write(b"long").await.is_err());
    let error = writer.close().await.unwrap_err();
    assert!(error.to_string().contains("unexpected bitrot buffer size"));
    let missing = disk
        .read_all(&ctx, "bucket".into(), "object/part.1".into())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&missing, &StorageError::FileNotFound));

    let abandoned = Arc::new(MemoryDrive::default());
    let mut writer = new_bitrot_writer(abandoned.clone(), &file, ShardIo::standalone(timeout));
    writer.write(b"abc").await.unwrap();
    drop(writer);
    tokio::time::timeout(timeout, abandoned.create_finished.notified())
        .await
        .unwrap();
    let missing = abandoned
        .read_all(&ctx, "bucket".into(), "object/part.1".into())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&missing, &StorageError::FileNotFound));
}

#[tokio::test]
async fn inline_streaming_bitrot_rejects_corruption_and_invalid_read_offsets() {
    let disk = Arc::new(MemoryDrive::default());
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let mut writer = new_streaming_bitrot_writer_buffer(buffer.clone(), 3);
    assert_eq!(
        writer.write(b"long").await.unwrap_err().to_string(),
        "unexpected bitrot buffer size"
    );
    writer.write(b"abc").await.unwrap();
    writer.write(b"de").await.unwrap();
    assert_eq!(
        writer.write(b"x").await.unwrap_err().to_string(),
        "bitrot write not allowed"
    );
    writer.close().await.unwrap();

    let spec = ShardReadSpec {
        volume: "bucket",
        file_path: "object/part.1",
        till_offset: 5,
        algo: HIGHWAY_HASH256_S,
        shard_size: 3,
    };
    let mut expected = buffer.lock().unwrap().clone();
    let mut reader = new_bitrot_reader(disk.clone(), expected.clone(), &spec, Vec::new());
    assert!(s3lite_errkit::has(
        &reader.read_at(&mut [0; 3], 1).await.unwrap_err(),
        &StorageError::Unexpected
    ));
    assert_eq!(reader.read_at(&mut [0; 3], 0).await.unwrap(), 3);
    assert!(s3lite_errkit::has(
        &reader.read_at(&mut [0; 3], 0).await.unwrap_err(),
        &StorageError::Unexpected
    ));

    *expected.last_mut().unwrap() ^= 1;
    let mut reader = new_bitrot_reader(disk, expected, &spec, Vec::new());
    assert!(s3lite_errkit::has(
        &reader.read_at(&mut [0; 2], 3).await.unwrap_err(),
        &StorageError::FileCorrupt
    ));
}

#[tokio::test]
async fn a_missing_shard_from_the_drive_keeps_its_file_not_found_error() {
    let spec = ShardReadSpec {
        volume: "bucket",
        file_path: "missing/part.1",
        till_offset: 3,
        algo: HIGHWAY_HASH256_S,
        shard_size: 3,
    };
    let mut reader = new_bitrot_reader(Arc::new(MemoryDrive::default()), Vec::new(), &spec, Vec::new());
    let error = reader.read_at(&mut [0; 3], 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
}

#[tokio::test]
async fn a_legacy_shard_checks_the_whole_file_before_serving_its_requested_range() {
    let ctx = Ctx::background();
    let disk = Arc::new(MemoryDrive::default());
    disk.write_all(&ctx, "bucket".into(), "object/part.1".into(), b"abcdef".to_vec())
        .await
        .unwrap();
    let spec = ShardReadSpec {
        volume: "bucket",
        file_path: "object/part.1",
        till_offset: 6,
        algo: SHA256,
        shard_size: 2,
    };
    let mut hash = SHA256.new();
    hash.write_from(b"abcdef").unwrap();
    let mut reader = new_bitrot_reader(disk.clone(), Vec::new(), &spec, hash.sum(&[]));
    let mut data = [0; 2];
    assert_eq!(reader.read_at(&mut data, 2).await.unwrap(), 2);
    assert_eq!(&data, b"cd");
    assert_eq!(reader.read_at(&mut data, 4).await.unwrap(), 2);
    assert_eq!(&data, b"ef");
    assert!(s3lite_errkit::has(
        &reader.read_at(&mut data, 6).await.unwrap_err(),
        &StorageError::LessData
    ));

    disk.write_all(&ctx, "bucket".into(), "object/part.1".into(), b"xbcdef".to_vec())
        .await
        .unwrap();
    reader.close().await;
    assert!(s3lite_errkit::has(
        &reader.read_at(&mut data, 2).await.unwrap_err(),
        &StorageError::FileCorrupt
    ));
}

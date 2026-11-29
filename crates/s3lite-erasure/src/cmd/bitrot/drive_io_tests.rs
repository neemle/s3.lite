use std::sync::{Arc, Mutex};
use std::time::Duration;

use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::erasure::{HIGHWAY_HASH256_S, SHA256};

use crate::cmd::{
    EncodeSink, ShardFileSpec, ShardIo, ShardReadSpec, new_bitrot_reader, new_bitrot_writer, new_erasure,
    new_streaming_bitrot_writer_buffer,
};
use crate::drive_tests::Drive;

const VOLUME: &str = "objects";
const PART: &str = "cover/part.1";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn streaming_shard_writer_publishes_framed_bytes_before_close_returns() {
    let drive = Arc::new(Drive::default());
    let spec = ShardFileSpec {
        origvolume: VOLUME,
        volume: VOLUME,
        file_path: PART,
        length: -1,
        shard_size: 4,
    };
    let mut writer = new_bitrot_writer(drive.clone(), &spec, ShardIo::standalone(Duration::from_secs(1)));
    writer.write(b"abcd").await.unwrap();
    writer.write(b"ef").await.unwrap();
    writer.close().await.unwrap();

    let framed = drive
        .read_all(&Ctx::background(), VOLUME.into(), PART.into())
        .await
        .unwrap();
    assert_eq!(framed.len(), 70);
    assert_eq!(&framed[32..36], b"abcd");
    assert_eq!(&framed[68..], b"ef");
    let params = ShardReadSpec {
        algo: HIGHWAY_HASH256_S,
        volume: VOLUME,
        file_path: PART,
        till_offset: 6,
        shard_size: 4,
    };
    let mut reader = new_bitrot_reader(drive.clone(), Vec::new(), &params, Vec::new());
    let mut first = [0; 4];
    assert_eq!(reader.read_at(&mut first, 0).await.unwrap(), first.len());
    assert_eq!(&first, b"abcd");
    let mut tail = [0; 2];
    assert_eq!(reader.read_at(&mut tail, 4).await.unwrap(), tail.len());
    assert_eq!(&tail, b"ef");
    reader.close().await;
    assert_eq!(reader.read_at(&mut tail, 4).await.unwrap(), tail.len());
    assert_eq!(&tail, b"ef");

    let error = reader.read_at(&mut first, 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::Unexpected), "{error:?}");
    let error = reader.read_at(&mut first, 1).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::Unexpected), "{error:?}");

    let mut empty = new_bitrot_reader(
        drive,
        Vec::new(),
        &ShardReadSpec {
            till_offset: 0,
            ..params
        },
        Vec::new(),
    );
    let error = empty.read_at(&mut first, 0).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
}

#[tokio::test]
async fn a_damaged_stream_reports_corruption_and_missing_streams_keep_the_drive_error() {
    let drive = Arc::new(Drive::default());
    let memory = Arc::new(Mutex::new(Vec::new()));
    let mut writer = new_streaming_bitrot_writer_buffer(memory.clone(), 4);
    writer.write(b"keep").await.unwrap();
    let mut framed = memory.lock().unwrap().clone();
    framed[32] ^= 1;
    let spec = ShardReadSpec {
        algo: HIGHWAY_HASH256_S,
        volume: VOLUME,
        file_path: PART,
        till_offset: 4,
        shard_size: 4,
    };
    let mut reader = new_bitrot_reader(drive.clone(), framed, &spec, Vec::new());
    let mut output = [0; 4];
    let error = reader.read_at(&mut output, 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "{error:?}");

    let mut reader = new_bitrot_reader(drive, Vec::new(), &spec, Vec::new());
    let error = reader.read_at(&mut output, 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "{error:?}");
}

#[tokio::test]
async fn legacy_whole_shard_reads_cache_the_verified_remainder_until_close() {
    let drive = Arc::new(Drive::default());
    let ctx = Ctx::background();
    let data = b"original";
    let mut hash = SHA256.new();
    hash.write_from(data).unwrap();
    let spec = ShardReadSpec {
        algo: SHA256,
        volume: VOLUME,
        file_path: PART,
        till_offset: data.len() as i64,
        shard_size: 4,
    };
    drive
        .write_all(&ctx, VOLUME.into(), PART.into(), data.to_vec())
        .await
        .unwrap();
    let mut reader = new_bitrot_reader(drive.clone(), Vec::new(), &spec, hash.sum(&[]));

    let mut buffer = [0; 4];
    assert_eq!(reader.read_at(&mut buffer, 0).await.unwrap(), 4);
    assert_eq!(&buffer, b"orig");
    drive
        .write_all(&ctx, VOLUME.into(), PART.into(), b"modified".to_vec())
        .await
        .unwrap();
    assert_eq!(reader.read_at(&mut buffer, 4).await.unwrap(), 4);
    assert_eq!(&buffer, b"inal");
    let error = reader.read_at(&mut buffer, 8).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::LessData), "{error:?}");
    reader.close().await;
    let error = reader.read_at(&mut buffer, 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "{error:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_an_unfinished_writer_aborts_the_drive_write() {
    let drive = Arc::new(Drive::default());
    let spec = ShardFileSpec {
        origvolume: VOLUME,
        volume: VOLUME,
        file_path: PART,
        length: 8,
        shard_size: 4,
    };
    let mut writer = new_bitrot_writer(drive.clone(), &spec, ShardIo::standalone(Duration::from_secs(2)));
    writer.write(b"abcd").await.unwrap();
    drop(writer);
    tokio::time::timeout(Duration::from_secs(2), drive.aborted.notified())
        .await
        .unwrap();
    assert!(drive.files.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn encoding_continues_at_quorum_after_a_drive_refuses_its_shard() {
    let ctx = Ctx::background();
    let coder = new_erasure(&ctx, 2, 1, 8).unwrap();
    let drive = Arc::new(Drive {
        write_error: Some(StorageError::VolumeNotFound),
        ..Default::default()
    });
    let pool = Arc::new(s3lite_kernel::domain::kernel::bpool::new_byte_pool_cap(1, 64, 64));
    let io = ShardIo {
        drive_timeout: Duration::from_secs(2),
        pool,
    };
    let file = ShardFileSpec {
        origvolume: VOLUME,
        volume: VOLUME,
        file_path: PART,
        length: 12,
        shard_size: 4,
    };
    let outputs: [Arc<Mutex<Vec<u8>>>; 2] = std::array::from_fn(|_| Arc::default());
    let mut writers = vec![
        Some(new_bitrot_writer(drive, &file, io)),
        Some(new_streaming_bitrot_writer_buffer(outputs[0].clone(), 4)),
        Some(new_streaming_bitrot_writer_buffer(outputs[1].clone(), 4)),
    ];
    let mut source = std::io::Cursor::new(*b"one-datafollowuplast-end");
    let mut block = [0; 8];
    let sink = EncodeSink {
        writers: &mut writers,
        quorum: 2,
    };
    assert_eq!(
        coder.encode_value(&ctx, &mut source, sink, &mut block).await.unwrap(),
        24
    );
    assert!(writers[0].is_none());
    assert!(writers[1..].iter().all(Option::is_some));
    let first_output = outputs[0].lock().unwrap();
    assert_eq!(&first_output[32..36], b"data");
    assert_eq!(&first_output[68..72], b"owup");
    assert_eq!(&first_output[104..108], b"-end");
}

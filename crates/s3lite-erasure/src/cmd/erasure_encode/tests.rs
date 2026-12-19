use super::*;
use crate::cmd::bitrot::close_bitrot_writers;
use crate::cmd::bitrot_streaming::new_streaming_bitrot_writer_buffer;
use crate::cmd::erasure_coding::new_erasure;
use crate::cmd::{ShardFileSpec, new_bitrot_writer};
use crate::drive_tests::MemoryDrive;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::erasure::DEFAULT_BITROT_ALGORITHM;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[tokio::test]
async fn encoding_two_full_blocks_writes_each_block_and_leaves_offline_slots_empty() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let first = Arc::new(Mutex::new(Vec::new()));
    let second = Arc::new(Mutex::new(Vec::new()));
    let mut writers = vec![
        Some(new_streaming_bitrot_writer_buffer(first.clone(), erasure.shard_size().unwrap())),
        Some(new_streaming_bitrot_writer_buffer(second.clone(), erasure.shard_size().unwrap())),
        None,
    ];
    let n = erasure
        .encode_value(
            &ctx,
            &mut &b"abcdefgh"[..],
            EncodeSink {
                writers: &mut writers,
                quorum: 2,
            },
            &mut [0; 4],
        )
        .await
        .unwrap();
    assert_eq!(n, 8);
    let close_errors = close_bitrot_writers(&mut writers).await;
    assert!(close_errors[..2].iter().all(Option::is_none));
    assert!(matches!(
        close_errors[2].as_ref().unwrap().downcast_ref::<StorageError>(),
        Some(StorageError::DiskNotFound)
    ));

    let checksum_len = DEFAULT_BITROT_ALGORITHM.new().size();
    for (encoded, blocks) in [(first, [b"ab", b"ef"]), (second, [b"cd", b"gh"])] {
        let encoded = encoded.lock().unwrap();
        assert_eq!(encoded.len(), 2 * (checksum_len + 2));
        for (block, data) in encoded.chunks_exact(checksum_len + 2).zip(blocks) {
            let mut checksum = DEFAULT_BITROT_ALGORITHM.new();
            checksum.write_from(data).unwrap();
            assert_eq!(&block[..checksum_len], checksum.sum(&[]));
            assert_eq!(&block[checksum_len..], data);
        }
    }
}

#[tokio::test]
async fn empty_and_short_values_finish_without_an_extra_shard_block() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 1, 0, 4).unwrap();
    for mut input in [b"".as_slice(), b"abc"] {
        let expected = input;
        let output = Arc::new(Mutex::new(Vec::new()));
        let mut writers = vec![Some(new_streaming_bitrot_writer_buffer(
            output.clone(),
            erasure.shard_size().unwrap(),
        ))];
        let n = erasure
            .encode_value(
                &ctx,
                &mut input,
                EncodeSink {
                    writers: &mut writers,
                    quorum: 1,
                },
                &mut [0; 4],
            )
            .await
            .unwrap();
        assert_eq!(n, expected.len() as i64);
        let bytes = output.lock().unwrap();
        if expected.is_empty() {
            assert!(bytes.is_empty());
        } else {
            let checksum_len = DEFAULT_BITROT_ALGORITHM.new().size();
            assert_eq!(bytes.len(), checksum_len + expected.len());
            assert_eq!(&bytes[checksum_len..], expected);
        }
    }
}

#[tokio::test]
async fn a_failed_write_quorum_retains_the_offline_count_and_error_cause() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let mut writers = vec![None, None, None];
    let error = erasure
        .encode_value(
            &ctx,
            &mut &b"data"[..],
            EncodeSink {
                writers: &mut writers,
                quorum: 2,
            },
            &mut [0; 4],
        )
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum));
    assert!(error.to_string().ends_with("(offline-disks=3/3)"));
    assert_eq!(writers.len(), 3);
    assert!(writers.iter().all(Option::is_none));

    writers.pop();
    let error = erasure
        .encode_value(
            &ctx,
            &mut &b"data"[..],
            EncodeSink {
                writers: &mut writers,
                quorum: 2,
            },
            &mut [0; 4],
        )
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<RequestError>(),
        Some(RequestError::InvalidArgument)
    ));
    assert_eq!(writers.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_failure_drops_one_writer_and_keeps_the_other_shards() {
    let ctx = Ctx::background();
    let mut drive = MemoryDrive::default();
    drive.write_error = Some(StorageError::DiskFull);
    let drive = Arc::new(drive);
    let pool = Arc::new(crate::internal::bpool::new_byte_pool_cap(1, 16, 64));
    let erasure = new_erasure(&ctx, 2, 1, 128).unwrap().with_pool(pool);
    let spec = ShardFileSpec {
        origvolume: "bucket",
        volume: "bucket",
        file_path: "object/part.1",
        length: 64,
        shard_size: 64,
    };
    let bad = new_bitrot_writer(drive.clone(), &spec, erasure.shard_io(Duration::from_secs(10)));
    tokio::time::timeout(Duration::from_secs(10), drive.create_finished.notified())
        .await
        .unwrap();
    let second = Arc::new(Mutex::new(Vec::new()));
    let parity = Arc::new(Mutex::new(Vec::new()));
    let mut writers = vec![
        Some(bad),
        Some(new_streaming_bitrot_writer_buffer(second.clone(), 64)),
        Some(new_streaming_bitrot_writer_buffer(parity.clone(), 64)),
    ];
    let mut input = [b'a'; 128];
    input[64..].fill(b'b');
    let n = erasure
        .encode_value(
            &ctx,
            &mut input.as_slice(),
            EncodeSink {
                writers: &mut writers,
                quorum: 2,
            },
            &mut [0; 128],
        )
        .await
        .unwrap();
    assert_eq!(n, 128);
    assert!(writers[0].is_none());
    let checksum = DEFAULT_BITROT_ALGORITHM.new().size();
    assert_eq!(&second.lock().unwrap()[checksum..], &input[64..]);
    let shards = erasure.encode_data(&ctx, &input).unwrap();
    assert_eq!(&parity.lock().unwrap()[checksum..], shards[2]);
}

#[tokio::test]
async fn a_source_read_failure_finishes_without_committing_shards() {
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::ReadBuf;

    struct FailedSource;

    impl AsyncRead for FailedSource {
        fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()))
        }
    }

    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 1, 0, 4).unwrap();
    let output = Arc::new(Mutex::new(Vec::new()));
    let mut writers = vec![Some(new_streaming_bitrot_writer_buffer(output.clone(), 4))];
    let error = erasure
        .encode_value(
            &ctx,
            &mut FailedSource,
            EncodeSink {
                writers: &mut writers,
                quorum: 1,
            },
            &mut [0; 4],
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::BrokenPipe
    );
    assert!(output.lock().unwrap().is_empty());
    assert!(writers[0].is_some());

    let error = Erasure::default()
        .encode_value(
            &ctx,
            &mut b"data".as_slice(),
            EncodeSink {
                writers: &mut Vec::new(),
                quorum: 1,
            },
            &mut [0; 4],
        )
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref(),
        Some(crate::cmd::ShardError::Invalid("no data shards"))
    ));
}

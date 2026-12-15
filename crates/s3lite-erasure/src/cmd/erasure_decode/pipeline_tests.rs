use super::short_read_tests::reader;
use super::*;
use crate::cmd::{
    bitrot::ReadAt,
    bitrot_streaming::new_streaming_bitrot_writer_buffer,
    erasure_coding::{Erasure, new_erasure},
};
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_types::{
    cmd::storage_errors::StorageError,
    domain::types::{erasure_errors::ErasureError, typed_errors::RequestError},
    reloc::erasure::DEFAULT_BITROT_ALGORITHM,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

fn encode_shards(ctx: &Ctx, erasure: &Erasure, data: &[u8]) -> Vec<Vec<u8>> {
    let mut files = vec![Vec::new(); erasure.data_blocks + erasure.parity_blocks];
    for block in data.chunks(erasure.block_size as usize) {
        for (file, bytes) in files.iter_mut().zip(erasure.encode_data(ctx, block).unwrap()) {
            file.extend(bytes);
        }
    }
    files
}

struct FailedShard {
    error: StorageError,
    closed: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl ReadAt for FailedShard {
    async fn read_at(&mut self, _: &mut [u8], _: i64) -> Result<usize> {
        Err(self.error.into())
    }

    async fn close(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

fn failed_shard(error: StorageError, closed: Arc<AtomicBool>) -> Option<ReaderAtShared> {
    Some(Arc::new(tokio::sync::Mutex::new(Box::new(FailedShard {
        error,
        closed,
    }))))
}

#[tokio::test]
async fn a_preferred_parity_shard_can_serve_a_range_across_three_blocks() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let data = b"abcdefghij";
    let mut readers: Vec<_> = encode_shards(&ctx, &erasure, data)
        .into_iter()
        .map(|bytes| reader(bytes, usize::MAX))
        .collect();
    readers[1] = None;
    let mut output = Vec::new();
    let request = DecodeRequest {
        range: DecodeRange { offset: 3, length: 6 },
        plan: ReadPlan {
            total_length: 10,
            prefer: &[true, true, true],
        },
    };
    let (size, error) = erasure.decode_value(&ctx, &mut output, readers, &request).await;
    assert_eq!(size, 6);
    assert_eq!(output, b"defghi");
    assert!(error.is_none());
}

#[tokio::test]
async fn decoded_data_reports_missing_before_corrupt_for_healing() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 2, 4).unwrap();
    let mut readers: Vec<_> = encode_shards(&ctx, &erasure, b"bier")
        .into_iter()
        .map(|bytes| reader(bytes, usize::MAX))
        .collect();
    let closed = Arc::new(AtomicBool::new(false));
    readers[0] = failed_shard(StorageError::FileCorrupt, closed.clone());
    readers[1] = failed_shard(StorageError::FileNotFound, closed.clone());
    let mut output = Vec::new();
    let request = DecodeRequest {
        range: DecodeRange { offset: 0, length: 4 },
        plan: ReadPlan {
            total_length: 4,
            prefer: &[true],
        },
    };
    let (size, error) = erasure.decode_value(&ctx, &mut output, readers, &request).await;
    assert_eq!(size, 4);
    assert_eq!(output, b"bier");
    assert!(s3lite_errkit::has(&error.unwrap(), &StorageError::FileNotFound));
    assert!(closed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn without_enough_shards_the_read_preserves_the_quorum_error() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let readers = vec![
        failed_shard(StorageError::DiskNotFound, Arc::new(AtomicBool::new(false))),
        None,
        None,
    ];
    let request = DecodeRequest {
        range: DecodeRange { offset: 0, length: 3 },
        plan: ReadPlan {
            total_length: 4,
            prefer: &[],
        },
    };
    let mut output = Vec::new();
    let (size, error) = erasure.decode_value(&ctx, &mut output, readers, &request).await;
    assert_eq!(size, -1);
    assert!(output.is_empty());
    let error = error.unwrap();
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum));
    assert!(error.to_string().ends_with("(offline-disks=1/3)"));
}

#[tokio::test]
async fn an_empty_window_succeeds_and_invalid_windows_write_nothing() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let plan = ReadPlan {
        total_length: 9,
        prefer: &[],
    };
    let mut output = Vec::new();
    let empty = DecodeRequest {
        range: DecodeRange { offset: 9, length: 0 },
        plan,
    };
    let (size, error) = erasure.decode_value(&ctx, &mut output, Vec::new(), &empty).await;
    assert_eq!(size, 0);
    assert!(error.is_none());
    for range in [
        DecodeRange { offset: -1, length: 1 },
        DecodeRange { offset: 2, length: -1 },
        DecodeRange { offset: 8, length: 2 },
    ] {
        let request = DecodeRequest { range, plan };
        let (size, error) = erasure.decode_value(&ctx, &mut output, Vec::new(), &request).await;
        assert_eq!(size, -1);
        assert!(s3lite_errkit::has(&error.unwrap(), &RequestError::InvalidArgument));
    }
    assert!(output.is_empty());
}

#[tokio::test]
async fn healing_rebuilds_only_the_requested_shard_and_reports_the_missing_part() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let bytes = b"abcdef";
    let shards = encode_shards(&ctx, &erasure, bytes);
    let mut readers: Vec<_> = shards.iter().cloned().map(|bytes| reader(bytes, usize::MAX)).collect();
    readers[0] = failed_shard(StorageError::FileNotFound, Arc::new(AtomicBool::new(false)));
    let output = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut writers = vec![Some(new_streaming_bitrot_writer_buffer(output.clone(), 2)), None, None];
    let plan = ReadPlan {
        total_length: bytes.len() as i64,
        prefer: &[],
    };
    let error = erasure.heal(&ctx, &mut writers, readers, &plan).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
    assert!(writers[0].is_some());
    assert!(writers[1..].iter().all(Option::is_none));

    let mut checksum = DEFAULT_BITROT_ALGORITHM.new();
    let mut expected = Vec::new();
    for block in shards[0].chunks(2) {
        checksum.reset();
        checksum.write_from(block).unwrap();
        expected.extend(checksum.sum(&[]));
        expected.extend_from_slice(block);
    }
    assert_eq!(*output.lock().unwrap(), expected);
}

#[tokio::test]
async fn a_read_can_retry_a_failed_drive_without_marking_the_shard_corrupt() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let mut readers: Vec<_> = encode_shards(&ctx, &erasure, b"read")
        .into_iter()
        .map(|bytes| reader(bytes, usize::MAX))
        .collect();
    let closed = Arc::new(AtomicBool::new(false));
    readers[0] = failed_shard(StorageError::FileAccessDenied, closed.clone());
    let request = DecodeRequest {
        range: DecodeRange { offset: 0, length: 4 },
        plan: ReadPlan {
            total_length: 4,
            prefer: &[true, false, false],
        },
    };
    let mut output = Vec::new();
    let (size, error) = erasure.decode_value(&ctx, &mut output, readers, &request).await;
    assert_eq!(size, 4);
    assert_eq!(output, b"read");
    assert!(error.is_none());
    assert!(closed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn errors_from_the_destination_are_reported_to_the_caller() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let readers = encode_shards(&ctx, &erasure, b"read")
        .into_iter()
        .map(|bytes| reader(bytes, 2))
        .collect();
    let (mut writer, receiver) = tokio::io::duplex(4);
    drop(receiver);
    let request = DecodeRequest {
        range: DecodeRange { offset: 0, length: 4 },
        plan: ReadPlan {
            total_length: 4,
            prefer: &[],
        },
    };
    let (size, error) = erasure.decode_value(&ctx, &mut writer, readers, &request).await;
    assert_eq!(size, -1);
    assert_eq!(
        error.unwrap().downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::BrokenPipe
    );
}

#[tokio::test]
async fn a_misconfigured_shard_set_cannot_be_reconstructed_or_healed() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 2, 4).unwrap();
    let token = erasure.encode_data(&ctx, b"read").unwrap();
    let readers = || vec![reader(token[0].clone(), 2), None, reader(token[2].clone(), 2)];
    let plan = ReadPlan {
        total_length: 4,
        prefer: &[],
    };
    let request = DecodeRequest {
        range: DecodeRange { offset: 0, length: 4 },
        plan,
    };
    let mut output = Vec::new();
    let (size, error) = erasure.decode_value(&ctx, &mut output, readers(), &request).await;
    assert_eq!(size, -1);
    assert!(output.is_empty());
    let error = error.unwrap();
    assert!(matches!(
        error.downcast_ref(),
        Some(crate::cmd::ShardError::Invalid("not one shard for every position"))
    ));

    let error = erasure.heal(&ctx, &mut Vec::new(), readers(), &plan).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let mut writers = vec![None, None, None, None];
    let error = erasure.heal(&ctx, &mut writers, readers(), &plan).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref(),
        Some(crate::cmd::ShardError::Invalid("not one shard for every position"))
    ));
    let error = erasure
        .heal(&ctx, &mut writers, vec![None, None, None, None], &plan)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum));
    let intact = token.into_iter().map(|bytes| reader(bytes, 2)).collect();
    let error = erasure.heal(&ctx, &mut writers, intact, &plan).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum));
    assert_eq!(writers.len(), 4);
}

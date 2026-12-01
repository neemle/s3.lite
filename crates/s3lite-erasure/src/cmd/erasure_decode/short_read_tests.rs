use super::{DecodeRange, DecodeRequest, ReadPlan, ReaderAtShared};
use crate::cmd::bitrot::ReadAt;
use crate::cmd::erasure_coding::new_erasure;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::storage_errors::StorageError;
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::io::AsyncReadExt;

// Random-access memory that can return the requested bytes a chunk at a time.
struct MemoryShard {
    bytes: Vec<u8>,
    max_chunk: usize,
}

#[async_trait::async_trait]
impl ReadAt for MemoryShard {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        let bytes = self.bytes.get(offset as usize..).unwrap_or_default();
        let count = bytes.len().min(buffer.len()).min(self.max_chunk);
        buffer[..count].copy_from_slice(&bytes[..count]);
        Ok(count)
    }

    async fn close(&mut self) {}
}

pub(super) fn reader(bytes: Vec<u8>, max_chunk: usize) -> Option<ReaderAtShared> {
    Some(Arc::new(Mutex::new(Box::new(MemoryShard { bytes, max_chunk }))))
}

#[tokio::test]
async fn a_truncated_shard_is_rebuilt_using_a_parity_reader() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let mut shards = erasure.encode_data(&ctx, b"byte").unwrap();
    shards[0].truncate(1);
    let readers = shards.into_iter().map(|shard| reader(shard, 2)).collect();
    let request = DecodeRequest { range: DecodeRange { offset: 0, length: 4 }, plan: ReadPlan { total_length: 4, prefer: &[] } };
    let mut output = Vec::new();
    let (written, error) = erasure.decode_value(&ctx, &mut output, readers, &request).await;
    assert_eq!(written, 4);
    assert_eq!(output, b"byte");
    assert!(matches!(error.unwrap().downcast_ref::<StorageError>(), Some(StorageError::FileCorrupt)));
}

#[tokio::test]
async fn a_shard_can_supply_a_complete_block_over_multiple_reads() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let shards = erasure.encode_data(&ctx, b"byte").unwrap();
    let readers = shards.into_iter().map(|shard| reader(shard, 1)).collect();
    let request = DecodeRequest { range: DecodeRange { offset: 0, length: 4 }, plan: ReadPlan { total_length: 4, prefer: &[] } };
    let mut output = Vec::new();
    let (written, error) = erasure.decode_value(&ctx, &mut output, readers, &request).await;
    assert_eq!(written, 4);
    assert_eq!(output, b"byte");
    assert!(error.is_none());
}

// The bitrot reader uses read_exact to fetch a block. A truncated shard yields
// an UnexpectedEof instead of the partial count returned by raw random-access readers.
struct ExactShard(Vec<u8>);

#[async_trait::async_trait]
impl ReadAt for ExactShard {
    async fn read_at(&mut self, buffer: &mut [u8], offset: i64) -> Result<usize> {
        let mut source = self.0.get(offset as usize..).unwrap_or_default();
        Ok(source.read_exact(buffer).await?)
    }

    async fn close(&mut self) {}
}

#[tokio::test]
async fn a_recovered_shard_with_unexpected_eof_is_reported_for_healing() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 4).unwrap();
    let mut shards = erasure.encode_data(&ctx, b"byte").unwrap();
    let truncated = ExactShard(shards[0][..1].to_vec());
    let mut readers: Vec<_> = shards.drain(..).map(|shard| reader(shard, 2)).collect();
    readers[0] = Some(Arc::new(Mutex::new(Box::new(truncated))));
    let request = DecodeRequest { range: DecodeRange { offset: 0, length: 4 }, plan: ReadPlan { total_length: 4, prefer: &[] } };
    let mut output = Vec::new();
    let (written, error) = erasure.decode_value(&ctx, &mut output, readers, &request).await;
    assert_eq!(written, 4);
    assert_eq!(output, b"byte");
    assert!(matches!(error.as_ref().and_then(|error| error.downcast_ref()), Some(StorageError::FileCorrupt)));
}

//! PORT OF go-src/cmd/erasure-utils.go (118 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::shard_coder::ShardError;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use tokio::io::{AsyncWrite, AsyncWriteExt};

// Writes all the data blocks from encoded blocks until requested
// outSize length. Provides a way to skip bytes until the offset. `offset` and `length` are not negative and
// `en_blocks` holds the data blocks (the caller validated both).
pub(crate) async fn write_data_blocks(destination: &mut (dyn AsyncWrite + Unpin + Send), en_blocks: &[Vec<u8>], data_blocks: usize, mut offset: i64, length: i64) -> Result<i64> {
    // Do we have enough data?
    let available: usize = en_blocks[..data_blocks].iter().map(Vec::len).sum();
    if (available as i64) < length {
        return Err(anyhow::Error::new(ShardError::ShortData));
    }

    // Counter to decrement total left to write.
    let mut write = length;

    // Counter to increment total written.
    let mut total_written: i64 = 0;

    // Write all data blocks to dst.
    for block in &en_blocks[..data_blocks] {
        // Skip blocks until we have reached our offset.
        if offset >= block.len() as i64 {
            // Decrement offset.
            offset -= block.len() as i64;
            continue;
        }

        // Skip until offset.
        let block = &block[offset as usize..];

        // Reset the offset for next iteration to read everything
        // from subsequent blocks.
        offset = 0;

        // Copy the block, or the part of it that is left to write. io.Writer contract: all of it or an error
        // (AsyncWrite::write may take less, a bounded pipe does).
        let n = std::cmp::min(write, block.len() as i64);
        destination.write_all(&block[..n as usize]).await?;
        write -= n;
        total_written += n;
        if write == 0 {
            break;
        }
    }

    // Success.
    Ok(total_written)
}

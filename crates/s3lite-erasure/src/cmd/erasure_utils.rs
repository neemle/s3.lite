//! PORT OF go-src/cmd/erasure-utils.go (118 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use tokio::io::{AsyncWrite, AsyncWriteExt};

// getDataBlockLen - get length of data blocks from encoded blocks.
pub fn get_data_block_len(en_blocks: &[Vec<u8>], data_blocks: usize) -> usize {
    let mut size = 0;
    // Figure out the data block length.
    for block in &en_blocks[..data_blocks] {
        size += block.len();
    }
    size
}

// Writes all the data blocks from encoded blocks until requested
// outSize length. Provides a way to skip bytes until the offset.
pub async fn write_data_blocks(destination: &mut (dyn AsyncWrite + Unpin + Send), en_blocks: &[Vec<u8>], data_blocks: usize, mut offset: i64, length: i64) -> Result<i64> {
    // Offset and out size cannot be negative.
    if offset < 0 || length < 0 {
        return Err(StorageError::Unexpected.into());
    }

    // Do we have enough blocks?
    if en_blocks.len() < data_blocks {
        return Err(anyhow::Error::new(ShardError::TooFewShards));
    }

    // Do we have enough data?
    if (get_data_block_len(en_blocks, data_blocks) as i64) < length {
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

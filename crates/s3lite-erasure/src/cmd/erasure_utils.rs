//! PORT OF go-src/cmd/erasure-utils.go (118 lines)
#![warn(unused_must_use)]
use crate::cmd::ShardError;
use crate::prelude::Result;
use tokio::io::{AsyncWrite, AsyncWriteExt};

#[cfg(test)]
mod tests;

// Writes the requested byte span from the data shards of one block.
// The caller passes a range within the block and data shards filled to its shard size.
pub(crate) async fn write_data_blocks(destination: &mut (dyn AsyncWrite + Unpin + Send), en_blocks: &[Vec<u8>], data_blocks: usize, mut offset: i64, length: i64) -> Result<()> {
    let data = &en_blocks[..data_blocks];
    let available: usize = data.iter().map(Vec::len).sum();
    if (available as i64) < offset.saturating_add(length) {
        return Err(ShardError::ShortData.into());
    }

    let mut write = length;

    // Write all data blocks to dst.
    for block in data {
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
        if write == 0 {
            break;
        }
    }

    Ok(())
}

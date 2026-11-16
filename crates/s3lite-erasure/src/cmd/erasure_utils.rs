//! PORT OF go-src/cmd/erasure-utils.go (118 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::vendor::reedsolomon; // github.com/klauspost/reedsolomon
use base64::Engine;
use tokio::io::{AsyncWrite, AsyncWriteExt};

// getDataBlockLen - get length of data blocks from encoded blocks.
pub fn getDataBlockLen(enBlocks: &[Vec<u8>], dataBlocks: usize) -> usize {
    let mut size = 0;
    // Figure out the data block length.
    for block in &enBlocks[..dataBlocks] {
        size += block.len();
    }
    size
}

// Writes all the data blocks from encoded blocks until requested
// outSize length. Provides a way to skip bytes until the offset.
pub async fn writeDataBlocks(ctx: &Ctx, dst: &mut (dyn AsyncWrite + Unpin + Send), enBlocks: &[Vec<u8>], dataBlocks: usize, mut offset: i64, length: i64) -> Result<i64> {
    // Offset and out size cannot be negative.
    if offset < 0 || length < 0 {
        return Err(StorageError::Unexpected.into());
    }

    // Do we have enough blocks?
    if enBlocks.len() < dataBlocks {
        return Err(anyhow::Error::new(reedsolomon::ShardError::TooFewShards));
    }

    // Do we have enough data?
    if (getDataBlockLen(enBlocks, dataBlocks) as i64) < length {
        return Err(anyhow::Error::new(reedsolomon::ShardError::ShortData));
    }

    // Counter to decrement total left to write.
    let mut write = length;

    // Counter to increment total written.
    let mut totalWritten: i64 = 0;

    // Write all data blocks to dst.
    for block in &enBlocks[..dataBlocks] {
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

        // We have written all the blocks, write the last remaining block.
        if write < block.len() as i64 {
            // io.Writer contract: all of it or an error (AsyncWrite::write may take less; a bounded pipe does).
            dst.write_all(&block[..write as usize]).await?;
            totalWritten += write;
            break;
        }

        // Copy the block.
        dst.write_all(block).await?;
        let n = block.len();

        // Decrement output size.
        write -= n as i64;

        // Increment written.
        totalWritten += n as i64;
    }

    // Success.
    Ok(totalWritten)
}

// returns deploymentID from uploadID
pub fn getDeplIDFromUpload(uploadID: &str) -> Result<String> {
    let uploadBytes = match base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(uploadID) {
        Ok(b) => b,
        Err(err) => return Err(anyhow!("error parsing uploadID {} ({})", uploadID, err)),
    };
    let s = String::from_utf8_lossy(&uploadBytes).to_string();
    let slc: Vec<&str> = s.splitn(2, ".").collect();
    if slc.len() != 2 {
        return Err(anyhow!("uploadID {} has incorrect format", uploadID));
    }
    Ok(slc[0].to_string())
}

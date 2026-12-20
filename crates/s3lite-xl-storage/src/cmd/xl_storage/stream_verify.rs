//! Verifying a stored shard file against the hashes its metadata records, through the shard format of the on-disk form.

use crate::cmd::xl_storage::BitrotSpec;
use crate::prelude::{Error, Result};
use s3lite_ports::ports::shards::{ShardDigest, ShardFormat};
use s3lite_stored_model::{ShardGeometry, WholeFileDigest};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BitrotAlgorithm, HIGHWAY_HASH256_S};
use s3lite_v1_shards::V1Shards;
use tokio::io::{AsyncRead, AsyncReadExt};

/// The bytes of the hash in front of every shard.
const HASH_LENGTH: usize = 32;

/// The bytes a stream is read by: what is held of a file does not grow with the size its metadata names.
const BUFFER_LENGTH: usize = 32 * 1024;

fn corrupt() -> Error {
    StorageError::FileCorrupt.into()
}

/// Verifies the `size` bytes `reader` yields: a streaming file holds a hash in front of every shard, the file of a
/// whole-file algorithm is one hash over all its bytes.
pub(crate) async fn verify_stream(reader: &mut (dyn AsyncRead + Unpin + Send), size: i64, spec: &BitrotSpec<'_>) -> Result<()> {
    if spec.algo == HIGHWAY_HASH256_S {
        return verify_framed(reader, size, spec.part_size, spec.shard_size).await;
    }
    verify_whole_file(reader, size, spec.algo, spec.sum).await
}

// Takes everything `reader` yields into `digest`, `buffer` bytes at a time: the number of bytes read.
async fn hash_stream(reader: &mut (dyn AsyncRead + Unpin + Send), digest: &mut dyn ShardDigest, buffer: &mut [u8]) -> std::io::Result<i64> {
    let mut total: i64 = 0;
    loop {
        match reader.read(buffer).await? {
            0 => return Ok(total),
            read => {
                digest.update(&buffer[..read]);
                total += read as i64;
            }
        }
    }
}

// One hash over all `size` bytes; a premature end, a failing read or another sum is bitrot.
async fn verify_whole_file(reader: &mut (dyn AsyncRead + Unpin + Send), size: i64, algo: BitrotAlgorithm, want: &[u8]) -> Result<()> {
    let Some(which) = algo.whole_file_digest() else {
        return Err(StorageError::BitrotHashAlgoInvalid.into());
    };
    let mut digest = V1Shards.digest(which);
    let read = hash_stream(reader, &mut *digest, &mut vec![0u8; BUFFER_LENGTH]).await;
    if read.ok() != Some(size) || digest.sum() != want {
        return Err(corrupt());
    }
    Ok(())
}

// A file of a part of `part_size` bytes in shards of `shard_size` bytes: every shard is preceded by its hash.
async fn verify_framed(reader: &mut (dyn AsyncRead + Unpin + Send), size: i64, part_size: i64, shard_size: i64) -> Result<()> {
    // The framing depends on nothing but the shard size: a block of a one-shard code is its shard.
    let framing = V1Shards.coder(ShardGeometry { data_shards: 1, parity_shards: 0, block_size: shard_size }).ok();
    let expected = framing.and_then(|coder| coder.file_length(u64::try_from(part_size).ok()).ok().flatten());
    // A file of another size than the part takes is corrupt, and so is a part the shard format has no file for.
    let Some(expected) = expected else {
        return Err(corrupt());
    };
    if i64::try_from(expected).ok() != Some(size) {
        return Err(corrupt());
    }
    verify_shards(reader, size, shard_size).await
}

// The hash of a shard is the whole-file hash of the shard format over its bytes, so the shard is hashed as it is read.
async fn verify_shards(reader: &mut (dyn AsyncRead + Unpin + Send), size: i64, shard_size: i64) -> Result<()> {
    let mut left = size;
    let mut hash = [0u8; HASH_LENGTH];
    let mut digest = V1Shards.digest(WholeFileDigest::HighwayHash256);
    let mut buffer = vec![0u8; BUFFER_LENGTH];
    while left > 0 {
        // A failing read of a file of the right size is no bitrot of the shard but a failure of the drive.
        reader.read_exact(&mut hash).await?;
        left -= HASH_LENGTH as i64;
        let wanted = left.min(shard_size).max(0) as u64;
        digest.reset();
        // A shard that cannot be read, whatever interrupts the read, is bitrot of the shard.
        let Ok(read) = hash_stream(&mut (&mut *reader).take(wanted), &mut *digest, &mut buffer).await else {
            return Err(corrupt());
        };
        left -= read;
        if digest.sum() != hash {
            return Err(corrupt());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

//! The lengths of the shard files of a part, as the shard format of the on-disk form gives them.

use crate::prelude::Result;
use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{ShardError, ShardGeometry};
use s3lite_types::cmd::ErasureInfo;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_v1_shards::V1Shards;

/// Metadata whose erasure layout or part length the shard format refuses is corrupt: nothing is read from it, and no
/// length is made up for it.
fn corrupt(_: ShardError) -> crate::prelude::Error {
    StorageError::FileCorrupt.into()
}

fn coder(erasure: &ErasureInfo) -> std::result::Result<Box<dyn ShardCoder>, ShardError> {
    let shards = |count: usize| u8::try_from(count).map_err(|_| ShardError::Invalid("more than 256 shards"));
    V1Shards.coder(ShardGeometry {
        data_shards: shards(erasure.data_blocks)?,
        parity_shards: shards(erasure.parity_blocks)?,
        block_size: erasure.block_size,
    })
}

/// The bytes of a part of `size` bytes in one shard file, hashes not counted; `-1`, an unknown size, stays `-1`.
pub(crate) fn data_length(erasure: &ErasureInfo, size: i64) -> Result<i64> {
    let stored = if size == -1 { None } else { Some(u64::try_from(size).map_err(|_| corrupt(ShardError::Invalid("negative part size")))?) };
    let length = coder(erasure).and_then(|coder| coder.data_length(stored)).map_err(corrupt)?;
    // The shard bytes of a part never exceed the part, which is no longer than an i64 counts.
    Ok(length.map_or(-1, |length| length as i64))
}

/// The bytes of a shard file between two hashes.
pub(crate) fn shard_size(erasure: &ErasureInfo) -> Result<i64> {
    // A shard of a full block is no longer than the block, whose size is an i64.
    coder(erasure).map(|coder| coder.shard_size() as i64).map_err(corrupt)
}

#[cfg(test)]
mod tests;

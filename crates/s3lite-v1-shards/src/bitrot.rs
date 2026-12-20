//! The streaming integrity hash: a shard file holds, block after block, the hash of the block's shard and the shard.

use highway::{HighwayHash, HighwayHasher, Key};
use s3lite_stored_model::ShardState;

pub const HASH_LENGTH: usize = 32;

const KEY: [u8; HASH_LENGTH] = [
    0x4b, 0xe7, 0x34, 0xfa, 0x8e, 0x23, 0x8a, 0xcd, 0x26, 0x3e, 0x83, 0xe6, 0xbb, 0x96, 0x85, 0x52, //
    0x04, 0x0f, 0x93, 0x5d, 0xa3, 0x9f, 0x44, 0x14, 0x97, 0xe0, 0x9d, 0x13, 0x22, 0xde, 0x36, 0xa0,
];

pub(crate) fn key() -> Key {
    Key(std::array::from_fn(|word| {
        u64::from_le_bytes(std::array::from_fn(|byte| KEY[8 * word + byte]))
    }))
}

pub fn hash(shard: &[u8]) -> [u8; HASH_LENGTH] {
    let words = HighwayHasher::new(key()).hash256(shard);
    std::array::from_fn(|i| words[i / 8].to_le_bytes()[i % 8])
}

pub fn frame(shard: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(HASH_LENGTH + shard.len());
    chunk.extend_from_slice(&hash(shard));
    chunk.extend_from_slice(shard);
    chunk
}

/// Length of the chunk of a shard of `shard_length` bytes; no bytes make no chunk.
pub fn chunk_length(shard_length: usize) -> usize {
    if shard_length == 0 {
        0
    } else {
        HASH_LENGTH + shard_length
    }
}

/// The shard inside a chunk of the expected length whose hash holds.
pub fn open(chunk: &[u8], shard_length: usize) -> Result<&[u8], ShardState> {
    let expected = chunk_length(shard_length);
    if chunk.len() < expected {
        return Err(ShardState::Short);
    }
    if chunk.len() > expected {
        return Err(ShardState::Damaged);
    }
    if shard_length == 0 {
        return Ok(chunk);
    }
    let (stored, shard) = chunk.split_at(HASH_LENGTH);
    if stored == hash(shard) {
        Ok(shard)
    } else {
        Err(ShardState::Damaged)
    }
}

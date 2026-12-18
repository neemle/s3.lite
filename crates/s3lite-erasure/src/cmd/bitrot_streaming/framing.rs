//! What the shard writers and readers take from the shard format: how a shard file frames its blocks.

use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{ShardError, ShardGeometry};
use s3lite_v1_shards::V1Shards;

/// Refused only for a shard size that admits no block.
pub(crate) type Framing = std::result::Result<Box<dyn ShardCoder>, ShardError>;

// How a shard file that takes `shard_size` bytes of every block is framed. The framing depends on nothing else, and a
// block of a one-shard code is its shard.
pub(crate) fn shard_framing(shard_size: i64) -> Framing {
    V1Shards.coder(ShardGeometry { data_shards: 1, parity_shards: 0, block_size: shard_size })
}

// The size of the shard file as stored; -1 when the length of the data is unknown (compressed objects).
pub(super) fn stored_file_size(framing: &Framing, length: i64) -> i64 {
    let framed = framing.as_ref().ok().and_then(|coder| coder.file_length(u64::try_from(length).ok()).ok().flatten());
    framed.and_then(|framed| i64::try_from(framed).ok()).unwrap_or(-1)
}

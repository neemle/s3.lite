//! The arithmetic of blocks and shard files.

use crate::bitrot::HASH_LENGTH;
use s3lite_stored_model::{BlockSpan, ShardError, ShardGeometry};

/// The code over GF(2^8) takes no more shards, data and parity together.
const MAXIMUM_SHARDS: usize = 256;

const OUT_OF_RANGE: ShardError = ShardError::Invalid("length out of range");

#[derive(Debug, Clone, Copy)]
pub struct Geometry {
    data_shards: usize,
    parity_shards: usize,
    block_size: u64,
}

impl Geometry {
    pub fn new(wanted: ShardGeometry) -> Result<Self, ShardError> {
        let data_shards = usize::from(wanted.data_shards);
        let parity_shards = usize::from(wanted.parity_shards);
        let refusal = match () {
            () if data_shards == 0 => "no data shards",
            () if data_shards + parity_shards > MAXIMUM_SHARDS => "more than 256 shards",
            () if wanted.block_size <= 0 => "block size not positive",
            () => {
                return Ok(Self {
                    data_shards,
                    parity_shards,
                    block_size: wanted.block_size.unsigned_abs(),
                });
            }
        };
        Err(ShardError::Invalid(refusal))
    }

    pub fn data_shards(&self) -> usize {
        self.data_shards
    }

    pub fn parity_shards(&self) -> usize {
        self.parity_shards
    }

    pub fn total_shards(&self) -> usize {
        self.data_shards + self.parity_shards
    }

    pub fn block_size(&self) -> u64 {
        self.block_size
    }

    /// Bytes of one shard of a block of `block_length` bytes.
    pub fn shard_length(&self, block_length: u64) -> u64 {
        block_length.div_ceil(self.data_shards as u64)
    }

    pub fn data_length(&self, stored_length: u64) -> u64 {
        let whole = stored_length / self.block_size;
        whole * self.shard_length(self.block_size) + self.shard_length(stored_length % self.block_size)
    }

    pub fn file_length(&self, stored_length: u64) -> Result<u64, ShardError> {
        self.framed_prefix(stored_length, stored_length)
    }

    /// Bytes of a shard file from one block to the next.
    pub fn stride(&self) -> u64 {
        HASH_LENGTH as u64 + self.shard_length(self.block_size)
    }

    /// The shard bytes of a shard file up to the end of the block after the one `end` falls in, or all of them if that
    /// comes first; hashes not counted.
    pub fn data_prefix(&self, stored_length: u64, end: u64) -> u64 {
        let blocks = (end / self.block_size).saturating_add(1);
        blocks
            .saturating_mul(self.shard_length(self.block_size))
            .min(self.data_length(stored_length))
    }

    /// The shard file up to the end of the block after the one `end` falls in, or the whole file if that comes first.
    pub fn framed_prefix(&self, stored_length: u64, end: u64) -> Result<u64, ShardError> {
        let shard_size = self.shard_length(self.block_size);
        let data = self.data_prefix(stored_length, end);
        let hashes = data.div_ceil(shard_size).checked_mul(HASH_LENGTH as u64);
        hashes.and_then(|hashes| data.checked_add(hashes)).ok_or(OUT_OF_RANGE)
    }

    pub fn block_count(&self, stored_length: u64) -> u64 {
        stored_length.div_ceil(self.block_size)
    }

    pub fn block_span(&self, stored_length: u64, block: u64) -> Result<Option<BlockSpan>, ShardError> {
        if block >= self.block_count(stored_length) {
            return Ok(None);
        }
        let span = |offset| self.span_at(offset, stored_length - block * self.block_size);
        block.checked_mul(self.stride()).map(span).map(Some).ok_or(OUT_OF_RANGE)
    }

    /// The span of the block that starts at `offset` of a shard file with `remaining` stored bytes from there on.
    pub fn span_at(&self, offset: u64, remaining: u64) -> BlockSpan {
        let block_length = remaining.min(self.block_size);
        BlockSpan {
            offset,
            chunk_length: HASH_LENGTH as u64 + self.shard_length(block_length),
            block_length,
        }
    }
}

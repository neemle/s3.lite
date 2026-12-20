use s3lite_stored_model::{
    BlockSpan, DecodedShards, ScanDepth, SetPlacement, ShardError, ShardGeometry, ShardSource, ShardState,
    WholeFileDigest,
};
use std::ops::Range;

/// How the stored bytes of a part are spread over the drives of a set.
pub trait ShardFormat: Send + Sync {
    /// The set of a pool that holds an object; `name` is the encoded object key.
    fn set_of(&self, name: &[u8], placement: &SetPlacement) -> Result<usize, ShardError>;

    /// The shard number (from 1) held by each drive position of the set.
    fn distribution(&self, bucket: &str, name: &[u8], drives: usize) -> Result<Vec<u8>, ShardError>;

    fn coder(&self, geometry: ShardGeometry) -> Result<Box<dyn ShardCoder>, ShardError>;

    /// A running hash of a whole shard file, as the metadata of an older object names it.
    fn digest(&self, which: WholeFileDigest) -> Box<dyn ShardDigest>;
}

/// The running hash of a whole shard file.
pub trait ShardDigest: Send {
    /// Takes more bytes of the file.
    fn update(&mut self, bytes: &[u8]);

    /// The hash of the bytes taken so far; the running state is left as it is.
    fn sum(&self) -> Vec<u8>;

    /// Forgets the bytes taken.
    fn reset(&mut self);
}

/// Coding of one geometry. Shard files and chunks are indexed by shard number less one, not by drive position. A chunk
/// is the piece of one block in a shard file, its integrity hash included.
pub trait ShardCoder: Send + Sync {
    /// Bytes one shard takes of a block of the full block size, hash not counted: how much a writer of shard files
    /// puts between two hashes.
    fn shard_size(&self) -> u64;

    /// Shard bytes in one shard file, hashes not counted; an unknown length stays unknown.
    fn data_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError>;

    /// Length of one shard file as stored; an unknown length stays unknown.
    fn file_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError>;

    /// Where block `block` of a part lies in each shard file; `None` past the last block.
    fn block_span(&self, stored_length: u64, block: u64) -> Result<Option<BlockSpan>, ShardError>;

    fn encode_block(&self, block: &[u8]) -> Result<Vec<Vec<u8>>, ShardError>;

    fn encode_part(&self, part: &[u8]) -> Result<Vec<Vec<u8>>, ShardError>;

    /// The integrity hash a shard file holds in front of `shard`: what a writer that frames the shards itself puts there.
    fn chunk_hash(&self, shard: &[u8]) -> [u8; 32];

    /// The shards of a block of any length, data shards first then parity, as bytes without integrity hashes: what a
    /// writer that frames the shards itself takes. No bytes give no shards, empty ones.
    fn split_block(&self, block: &[u8]) -> Result<Vec<Vec<u8>>, ShardError>;

    /// Fills in the empty data shards of a full set of shards, an empty one standing for a lost one; the parity shards
    /// are left as they are.
    fn rebuild_data(&self, shards: &mut [Vec<u8>]) -> Result<(), ShardError>;

    /// Fills in every empty shard of a full set of shards, an empty one standing for a lost one.
    fn rebuild_all(&self, shards: &mut [Vec<u8>]) -> Result<(), ShardError>;

    /// One block from the chunks at hand. A caller that reads block by block gives no chunk of a shard reported as
    /// anything but sound before, nor of a drive shard shorter than `read_length`.
    fn decode_block(&self, block_length: u64, chunks: &[Option<&[u8]>]) -> Result<DecodedShards, ShardError>;

    /// How long a shard file on a drive must be to take part in a read of the bytes `wanted` of a part.
    fn read_length(&self, stored_length: u64, wanted: Range<u64>) -> Result<u64, ShardError>;

    /// The same without the integrity hashes: how many bytes of shard data a read of the bytes `wanted` of a part asks
    /// of each shard file.
    fn read_data_length(&self, stored_length: u64, wanted: Range<u64>) -> Result<u64, ShardError>;

    /// The bytes `wanted` of a part. A shard that fails is dropped for the rest of the read; a drive shard shorter than
    /// `read_length` is not used at all, a shard in memory serves the blocks it holds in full.
    fn decode_range(
        &self,
        stored_length: u64,
        wanted: Range<u64>,
        shards: &[ShardSource<'_>],
    ) -> Result<DecodedShards, ShardError>;

    /// [`ShardCoder::decode_range`] asking the flagged shards before the others, as a server does for the shards of
    /// its own drives; flags of another length than the shards are ignored.
    fn decode_range_preferring(
        &self,
        stored_length: u64,
        wanted: Range<u64>,
        shards: &[ShardSource<'_>],
        prefer: &[bool],
    ) -> Result<DecodedShards, ShardError>;

    /// All chunks of a block, the lost ones among them, from the chunks at hand: what a heal writes back.
    fn rebuild_block(&self, block_length: u64, chunks: &[Option<&[u8]>]) -> Result<Vec<Vec<u8>>, ShardError> {
        let block = self.decode_block(block_length, chunks);
        block.and_then(|block| self.encode_block(&block.data))
    }

    /// The whole part, as `decode_range` reads it.
    fn decode_part(&self, stored_length: u64, shards: &[ShardSource<'_>]) -> Result<DecodedShards, ShardError>;

    /// What a heal scan makes of one shard: a shard in memory is verified in full by every scan, a drive shard by a
    /// deep scan; a normal scan of a drive shard checks its size only.
    fn scan(&self, stored_length: u64, depth: ScanDepth, shard: ShardSource<'_>) -> Result<ShardState, ShardError>;

    /// The normal scan of a drive shard from its length alone.
    fn check_size(&self, stored_length: u64, file_length: u64) -> ShardState;
}

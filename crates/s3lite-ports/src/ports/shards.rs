use s3lite_stored_model::{BlockSpan, DecodedShards, SetPlacement, ShardError, ShardGeometry};

/// How the stored bytes of a part are spread over the drives of a set.
pub trait ShardFormat: Send + Sync {
    /// The set of a pool that holds an object; `name` is the encoded object key.
    fn set_of(&self, name: &[u8], placement: &SetPlacement) -> Result<usize, ShardError>;

    /// The shard number (from 1) held by each drive position of the set.
    fn distribution(&self, bucket: &str, name: &[u8], drives: usize) -> Result<Vec<u8>, ShardError>;

    fn coder(&self, geometry: ShardGeometry) -> Result<Box<dyn ShardCoder>, ShardError>;
}

/// Coding of one geometry. Shard files and chunks are indexed by shard number less one, not by drive position. A chunk
/// is the piece of one block in a shard file, its integrity hash included.
pub trait ShardCoder: Send + Sync {
    /// Shard bytes in one shard file, hashes not counted; an unknown length stays unknown.
    fn data_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError>;

    /// Length of one shard file as stored; an unknown length stays unknown.
    fn file_length(&self, stored_length: Option<u64>) -> Result<Option<u64>, ShardError>;

    /// Where block `block` of a part lies in each shard file; `None` past the last block.
    fn block_span(&self, stored_length: u64, block: u64) -> Result<Option<BlockSpan>, ShardError>;

    fn encode_block(&self, block: &[u8]) -> Result<Vec<Vec<u8>>, ShardError>;

    fn encode_part(&self, part: &[u8]) -> Result<Vec<Vec<u8>>, ShardError>;

    fn decode_block(&self, block_length: u64, chunks: &[Option<&[u8]>]) -> Result<DecodedShards, ShardError>;

    fn decode_part(&self, stored_length: u64, files: &[Option<&[u8]>]) -> Result<DecodedShards, ShardError>;
}

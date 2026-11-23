use s3lite_types::reloc::erasure::BitrotAlgorithm;

/// BitrotSpec is what bitrotVerify checks a part file against: its logical size, the hash algorithm and expected
/// sum and the size of one hashed shard.
pub(crate) struct BitrotSpec<'a> {
    pub part_size: i64,
    pub algo: BitrotAlgorithm,
    pub sum: &'a [u8],
    pub shard_size: i64,
}

use crate::reloc::erasure::BitrotAlgorithm;

// BitrotStreamSpec describes the stream `bitrotVerify` checks: the expected file size, the part and shard sizes it
// was written with and the algorithm.
pub struct BitrotStreamSpec {
    pub want_size: i64,
    pub part_size: i64,
    pub shard_size: i64,
    pub algo: BitrotAlgorithm,
}

use crate::reloc::usage_cache::DataUsageHash;

// compactLeaf - a compaction candidate: an entry with children and the number of objects below it.
pub(super) struct CompactLeaf {
    pub(super) objects: u64,
    pub(super) path: DataUsageHash,
}

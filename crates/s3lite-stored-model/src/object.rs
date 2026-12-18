use crate::parts::Parts;
use crate::version::{DataDirId, Entries, VersionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodingAlgorithm {
    ReedSolomon,
    /// The field is zero: the body of a version that has no shards names no algorithm, and the server reads it so.
    Unset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChecksumAlgorithm {
    HighwayStreaming,
    Unset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Erasure {
    pub coding: CodingAlgorithm,
    pub checksum: ChecksumAlgorithm,
    pub data_shards: usize,
    pub parity_shards: usize,
    pub block_size: i64,
    pub shard_index: usize,
    pub distribution: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectVersion {
    pub id: VersionId,
    pub data_dir: DataDirId,
    pub erasure: Erasure,
    pub parts: Parts,
    pub size: i64,
    pub modified_ns: i64,
    pub system: Option<Entries>,
    pub user: Option<Entries>,
}

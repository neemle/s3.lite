use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetHash {
    SipHash,
    Crc32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetPlacement {
    pub hash: SetHash,
    pub deployment: [u8; 16],
    pub sets: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShardGeometry {
    pub data_shards: u8,
    pub parity_shards: u8,
    pub block_size: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockSpan {
    pub offset: u64,
    pub chunk_length: u64,
    pub block_length: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShardState {
    /// No fault was found; a read does not look at a shard it has no need of.
    Sound,
    Missing,
    Short,
    Damaged,
}

/// Where a shard comes from, which decides how a short one is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShardSource<'bytes> {
    Absent,
    /// The shard file as a drive holds it.
    Drive(&'bytes [u8]),
    /// The shard file held in memory with its record: inline, or returned together with the record.
    Memory(&'bytes [u8]),
}

/// How thorough a heal scan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanDepth {
    Normal,
    Deep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedShards {
    pub data: Vec<u8>,
    pub states: Vec<ShardState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShardError {
    Invalid(&'static str),
    TooFewShards { sound: usize, needed: usize },
}

impl fmt::Display for ShardError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(what) => write!(out, "invalid shard request: {what}"),
            Self::TooFewShards { sound, needed } => write!(out, "{sound} sound shards, {needed} needed"),
        }
    }
}

impl std::error::Error for ShardError {}

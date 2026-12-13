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
    Sound,
    Missing,
    Short,
    Damaged,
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

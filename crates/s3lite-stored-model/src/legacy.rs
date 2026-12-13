use crate::version::Entries;

const ZERO_TIME: i64 = -62_135_596_800;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyTime {
    pub seconds: i64,
    pub nanos: u32,
}

impl Default for LegacyTime {
    fn default() -> Self {
        Self {
            seconds: ZERO_TIME,
            nanos: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LegacyObject {
    pub modified: LegacyTime,
    pub format_version: Vec<u8>,
    pub format: Vec<u8>,
    pub size: i64,
    pub data_dir: Vec<u8>,
    pub erasure: LegacyErasure,
    pub parts: Vec<LegacyPart>,
    pub meta: Entries,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LegacyErasure {
    pub algorithm: Vec<u8>,
    pub data_shards: i64,
    pub parity_shards: i64,
    pub block_size: i64,
    pub shard_index: i64,
    pub distribution: Vec<i64>,
    pub checksums: Vec<LegacyChecksum>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LegacyChecksum {
    pub part_number: i64,
    pub algorithm: u64,
    pub hash: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LegacyPart {
    pub number: i64,
    pub size: i64,
    pub client_size: i64,
    pub modified: LegacyTime,
    pub etag: Vec<u8>,
    pub index: Vec<u8>,
}

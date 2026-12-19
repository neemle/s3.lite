use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetHash {
    SipHash,
    Crc32,
}

/// The hashes of a whole shard file that objects of older servers carry in their metadata, one for the file, where the
/// current form puts a hash in front of every block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WholeFileDigest {
    Sha256,
    Blake2b512,
    HighwayHash256,
}

impl WholeFileDigest {
    /// The digest a metadata name stands for.
    pub fn of_name(name: &str) -> Option<Self> {
        match name {
            "sha256" => Some(Self::Sha256),
            "blake2b" => Some(Self::Blake2b512),
            "highwayhash256" => Some(Self::HighwayHash256),
            _ => None,
        }
    }

    /// The name metadata gives the digest.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Blake2b512 => "blake2b",
            Self::HighwayHash256 => "highwayhash256",
        }
    }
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
            Self::Invalid(what) => match servers_text(what) {
                Some(text) => out.write_str(text),
                None => write!(out, "invalid shard request: {what}"),
            },
            Self::TooFewShards { .. } => out.write_str("too few shards given"),
        }
    }
}

// The refusals a client or an operator can be shown keep the words of the original server's coder.
fn servers_text(what: &str) -> Option<&'static str> {
    Some(match what {
        "no data shards" => "cannot create Encoder with less than one data shard or less than zero parity shards",
        "more than 256 shards" => "cannot create Encoder with more than 256 data+parity shards",
        "shards of different lengths" => "shard sizes do not match",
        "no shard has any bytes" => "no shard data",
        "not one shard for every position" => "too few shards given",
        _ => return None,
    })
}

impl std::error::Error for ShardError {}

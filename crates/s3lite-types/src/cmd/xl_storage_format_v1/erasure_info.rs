use serde::{Deserialize, Serialize};
use crate::cmd::xl_storage_format_v1::ChecksumInfo;

/// ErasureInfo holds erasure coding and bitrot related information.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ErasureInfo {
    // Algorithm is the string representation of erasure-coding-algorithm
    #[serde(rename = "algorithm")]
    pub algorithm: String,
    // DataBlocks is the number of data blocks for erasure-coding
    #[serde(rename = "data")]
    pub data_blocks: usize,
    // ParityBlocks is the number of parity blocks for erasure-coding
    #[serde(rename = "parity")]
    pub parity_blocks: usize,
    // BlockSize is the size of one erasure-coded block
    #[serde(rename = "blockSize")]
    pub block_size: i64,
    // Index is the index of the current disk
    #[serde(rename = "index")]
    pub index: usize,
    // Distribution is the distribution of the data and parity blocks
    #[serde(rename = "distribution")]
    pub distribution: Vec<usize>,
    // Checksums holds all bitrot checksums of all erasure encoded blocks
    #[serde(rename = "checksum", default, skip_serializing_if = "Vec::is_empty")]
    pub checksums: Vec<ChecksumInfo>,
}

impl ErasureInfo {
/// Equal equates current erasure info with newer erasure info.
    /// returns false if one of the following check fails
    /// - erasure algorithm is different
    /// - data blocks are different
    /// - parity blocks are different
    /// - block size is different
    /// - distribution array size is different
    /// - distribution indexes are different
    pub fn equal(&self, nei: &ErasureInfo) -> bool {
        let ei = self;
        if ei.algorithm != nei.algorithm {
            return false;
        }
        if ei.data_blocks != nei.data_blocks {
            return false;
        }
        if ei.parity_blocks != nei.parity_blocks {
            return false;
        }
        if ei.block_size != nei.block_size {
            return false;
        }
        if ei.distribution.len() != nei.distribution.len() {
            return false;
        }
        for (i, ecindex) in ei.distribution.iter().enumerate() {
            if *ecindex != nei.distribution[i] {
                return false;
            }
        }
        true
    }
}

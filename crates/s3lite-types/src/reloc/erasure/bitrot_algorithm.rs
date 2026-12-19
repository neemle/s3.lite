use serde::{Deserialize, Serialize};
use crate::reloc::erasure::constants::{BITROT_ALGORITHMS, BLAKE2B512, HIGHWAY_HASH256, HIGHWAY_HASH256_S, SHA256};
use crate::reloc::erasure::bitrot_verify::unsupported_bitrot_algorithm;
use crate::reloc::erasure::HighwayBitrot;
use crate::reloc::erasure::BitrotHash;
use s3lite_stored_model::WholeFileDigest;

impl BitrotAlgorithm {
// New returns a new hash.Hash calculating the given bitrot algorithm.
    pub fn new(&self) -> BitrotHash {
        match *self {
            SHA256 => BitrotHash::new(Box::new(sha2::Sha256::default()), 64),
            BLAKE2B512 => BitrotHash::new(Box::new(blake2::Blake2b512::default()), 128),
            HIGHWAY_HASH256 | HIGHWAY_HASH256_S => BitrotHash::new(Box::new(HighwayBitrot::new()), 32),
            _ => unsupported_bitrot_algorithm(),
        }
    }

// The whole-file digest the algorithm stands for, as the shard format of the on-disk form computes it; `None` for a
    // number that is no algorithm. The streaming algorithm takes the hash of its shards, which is the same function.
    pub fn whole_file_digest(&self) -> Option<WholeFileDigest> {
        match *self {
            SHA256 => Some(WholeFileDigest::Sha256),
            BLAKE2B512 => Some(WholeFileDigest::Blake2b512),
            HIGHWAY_HASH256 | HIGHWAY_HASH256_S => Some(WholeFileDigest::HighwayHash256),
            _ => None,
        }
    }

// Available reports whether the given algorithm is available.
    pub(crate) fn available(&self) -> bool {
        BITROT_ALGORITHMS.contains_key(self)
    }

// String returns the string identifier for a given bitrot algorithm.
    // If the algorithm is not supported String panics.
    pub fn string(&self) -> String {
        match BITROT_ALGORITHMS.get(self) {
            Some(name) => name.to_string(),
            None => unsupported_bitrot_algorithm(),
        }
    }
}

impl std::fmt::Display for BitrotAlgorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

/// BitrotAlgorithm specifies a algorithm used for bitrot protection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BitrotAlgorithm(pub u32);

impl BitrotAlgorithm {

}

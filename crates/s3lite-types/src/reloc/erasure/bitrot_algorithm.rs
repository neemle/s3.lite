use serde::{Deserialize, Serialize};
use crate::reloc::erasure::constants::{BITROT_ALGORITHMS, BLAKE2B512, HIGHWAY_HASH256, HIGHWAY_HASH256_S, SHA256};
use crate::reloc::erasure::bitrot_verify::unsupported_bitrot_algorithm;
use crate::reloc::erasure::HighwayBitrot;
use crate::reloc::erasure::BitrotHash;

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

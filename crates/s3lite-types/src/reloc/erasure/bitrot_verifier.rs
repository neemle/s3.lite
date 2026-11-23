use crate::reloc::erasure::BitrotAlgorithm;

// BitrotVerifier can be used to verify protected data.
#[derive(Clone, Debug, Default)]
pub struct BitrotVerifier {
    pub algorithm: BitrotAlgorithm,
    pub sum: Vec<u8>,
}

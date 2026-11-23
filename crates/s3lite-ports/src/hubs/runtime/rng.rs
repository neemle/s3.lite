use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;

/// Where random numbers come from (jitter, picks of a drive or a node, identifiers).
pub trait Rng: Send + Sync {
    fn next_u64(&self) -> u64;
    /// A number in `[0, 1)`.
    fn next_f64(&self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn fill_bytes(&self, dest: &mut [u8]) {
        for chunk in dest.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }
}

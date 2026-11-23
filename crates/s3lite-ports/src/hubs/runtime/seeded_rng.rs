use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::rng::Rng;

/// A random source that is the same on every run: a splitmix64 sequence from a seed (deterministic tests).
#[derive(Debug)]
pub struct SeededRng {
    pub(super) state: std::sync::atomic::AtomicU64,
}

impl SeededRng {
pub fn new(seed: u64) -> Self {
        Self { state: std::sync::atomic::AtomicU64::new(seed) }
    }
}

impl Rng for SeededRng {
    fn next_u64(&self) -> u64 {
        let mut z = self.state.fetch_add(0x9E37_79B9_7F4A_7C15, std::sync::atomic::Ordering::Relaxed).wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

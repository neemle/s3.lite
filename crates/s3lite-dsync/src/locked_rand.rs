//! PORT OF go-src/internal/dsync/locked_rand.go (45 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use parking_lot::Mutex as PMutex;
use rand::{Rng, SeedableRng};

// lockedRandSource provides protected rand source, implements rand.Source interface.
pub struct lockedRandSource {
    pub lk: PMutex<()>,
    pub src: std::cell::UnsafeCell<rand::rngs::StdRng>, // guarded by lk
}

// SAFETY: src is only accessed while holding lk.
unsafe impl Sync for lockedRandSource {}
unsafe impl Send for lockedRandSource {}

impl lockedRandSource {
    // rand.NewSource(seed) wrapped
    pub fn new(seed: i64) -> Self {
        lockedRandSource {
            lk: PMutex::new(()),
            src: std::cell::UnsafeCell::new(rand::rngs::StdRng::seed_from_u64(seed as u64)),
        }
    }

    // Int63 returns a non-negative pseudo-random 63-bit integer as an int64.
    pub fn Int63(&self) -> i64 {
        let _g = self.lk.lock();
        let n = unsafe { (*self.src.get()).next_u64() >> 1 } as i64;
        n
    }

    // Seed uses the provided seed value to initialize the generator to a
    // deterministic state.
    pub fn Seed(&self, seed: i64) {
        let _g = self.lk.lock();
        unsafe { *self.src.get() = rand::rngs::StdRng::seed_from_u64(seed as u64) };
    }
}

// Lets `rand.New(&lockedRandSource{..})` be expressed as `&mut &lockedRandSource` used as an RngCore.
impl rand::TryRng for &lockedRandSource {
    type Error = std::convert::Infallible;

    fn try_next_u32(&mut self) -> std::result::Result<u32, Self::Error> {
        Ok((self.Int63() >> 31) as u32)
    }

    fn try_next_u64(&mut self) -> std::result::Result<u64, Self::Error> {
        let _g = self.lk.lock();
        Ok(unsafe { (*self.src.get()).next_u64() })
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> std::result::Result<(), Self::Error> {
        let _g = self.lk.lock();
        unsafe { (*self.src.get()).fill_bytes(dest) };
        Ok(())
    }
}

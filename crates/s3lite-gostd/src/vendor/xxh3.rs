//! vendor shim `xxh3` (owner: G3) -- github.com/zeebo/xxh3 over `xxhash_rust::xxh3`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// Uint128 is the 128-bit hash result type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uint128 {
    pub Hi: u64,
    pub Lo: u64,
}

/// Hash returns the hash of the byte slice.
pub fn Hash(b: impl AsRef<[u8]>) -> u64 {
    xxhash_rust::xxh3::xxh3_64(b.as_ref())
}

/// HashString returns the hash of the string.
pub fn HashString(s: impl AsRef<str>) -> u64 {
    xxhash_rust::xxh3::xxh3_64(s.as_ref().as_bytes())
}

/// HashSeed returns the hash of the byte slice with the given seed.
pub fn HashSeed(b: impl AsRef<[u8]>, seed: u64) -> u64 {
    xxhash_rust::xxh3::xxh3_64_with_seed(b.as_ref(), seed)
}

/// HashStringSeed returns the hash of the string with the given seed.
pub fn HashStringSeed(s: impl AsRef<str>, seed: u64) -> u64 {
    xxhash_rust::xxh3::xxh3_64_with_seed(s.as_ref().as_bytes(), seed)
}

/// Hash128 returns the 128-bit hash of the byte slice.
pub fn Hash128(b: impl AsRef<[u8]>) -> Uint128 {
    let h = xxhash_rust::xxh3::xxh3_128(b.as_ref());
    Uint128 { Hi: (h >> 64) as u64, Lo: h as u64 }
}

/// HashString128 returns the 128-bit hash of the string.
pub fn HashString128(s: impl AsRef<str>) -> Uint128 {
    Hash128(s.as_ref().as_bytes())
}

/// Hash128Seed returns the 128-bit hash of the byte slice with the given seed.
pub fn Hash128Seed(b: impl AsRef<[u8]>, seed: u64) -> Uint128 {
    let h = xxhash_rust::xxh3::xxh3_128_with_seed(b.as_ref(), seed);
    Uint128 { Hi: (h >> 64) as u64, Lo: h as u64 }
}

/// Hasher implements hash.Hash64 (streaming).
pub struct Hasher {
    h: xxhash_rust::xxh3::Xxh3,
}

impl Default for Hasher {
    fn default() -> Self {
        Hasher { h: xxhash_rust::xxh3::Xxh3::new() }
    }
}

/// New returns a new Hasher.
pub fn New() -> Hasher {
    Hasher::default()
}

/// NewSeed returns a new Hasher with the given seed.
pub fn NewSeed(seed: u64) -> Hasher {
    Hasher { h: xxhash_rust::xxh3::Xxh3::with_seed(seed) }
}

impl Hasher {
    pub fn Reset(&mut self) {
        self.h.reset();
    }
    pub fn BlockSize(&self) -> usize {
        64
    }
    pub fn Size(&self) -> usize {
        8
    }
    pub fn Write(&mut self, b: &[u8]) -> (usize, Option<Error>) {
        self.h.update(b);
        (b.len(), None)
    }
    pub fn WriteString(&mut self, s: &str) -> (usize, Option<Error>) {
        self.Write(s.as_bytes())
    }
    pub fn Sum64(&self) -> u64 {
        self.h.digest()
    }
    pub fn Sum128(&self) -> Uint128 {
        let h = self.h.digest128();
        Uint128 { Hi: (h >> 64) as u64, Lo: h as u64 }
    }
    pub fn Sum(&self, mut b: Vec<u8>) -> Vec<u8> {
        b.extend_from_slice(&self.Sum64().to_be_bytes());
        b
    }
}

impl std::io::Write for Hasher {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.h.update(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

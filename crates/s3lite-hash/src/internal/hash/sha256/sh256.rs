//! PORT OF go-src/internal/hash/sha256/sh256.go (32 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use sha2::Digest;

// New initializes a new sha256.New()
pub fn New() -> sha2::Sha256 {
    <sha2::Sha256 as Digest>::new()
}

// Sum256 returns the SHA256 checksum of the data.
pub fn Sum256(data: &[u8]) -> [u8; Size] {
    let mut out = [0u8; Size];
    out.copy_from_slice(&sha2::Sha256::digest(data));
    out
}

// Size is the size of a SHA256 checksum in bytes.
pub const Size: usize = 32;

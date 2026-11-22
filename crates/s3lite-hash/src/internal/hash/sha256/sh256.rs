//! PORT OF go-src/internal/hash/sha256/sh256.go (32 lines)
#![warn(unused_must_use)]
use sha2::Digest;

// New initializes a new sha256.New()
pub fn new() -> sha2::Sha256 {
    <sha2::Sha256 as Digest>::new()
}

// Sum256 returns the SHA256 checksum of the data.
pub fn sum256(data: &[u8]) -> [u8; SIZE] {
    let mut out = [0u8; SIZE];
    out.copy_from_slice(&sha2::Sha256::digest(data));
    out
}

// Size is the size of a SHA256 checksum in bytes.
pub(crate) const SIZE: usize = 32;

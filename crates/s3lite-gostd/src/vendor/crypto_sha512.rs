//! vendor shim `crypto_sha512` (owner: G2) -- port of Go's `crypto/sha512` over the `sha2` crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use sha2::Digest;

/// Size is the size, in bytes, of a SHA-512 checksum.
pub const Size: usize = 64;
/// Size224 is the size, in bytes, of a SHA-512/224 checksum.
pub const Size224: usize = 28;
/// Size256 is the size, in bytes, of a SHA-512/256 checksum.
pub const Size256: usize = 32;
/// Size384 is the size, in bytes, of a SHA-384 checksum.
pub const Size384: usize = 48;
/// BlockSize is the block size, in bytes, of the SHA-512 hash functions.
pub const BlockSize: usize = 128;

/// New returns a new hash.Hash computing the SHA-512 checksum.
pub fn New() -> sha2::Sha512 {
    <sha2::Sha512 as Digest>::new()
}

/// New512_224 returns a new hash.Hash computing the SHA-512/224 checksum.
pub fn New512_224() -> sha2::Sha512_224 {
    <sha2::Sha512_224 as Digest>::new()
}

/// New512_256 returns a new hash.Hash computing the SHA-512/256 checksum.
pub fn New512_256() -> sha2::Sha512_256 {
    <sha2::Sha512_256 as Digest>::new()
}

/// New384 returns a new hash.Hash computing the SHA-384 checksum.
pub fn New384() -> sha2::Sha384 {
    <sha2::Sha384 as Digest>::new()
}

/// Sum512 returns the SHA512 checksum of the data.
pub fn Sum512(data: &[u8]) -> [u8; Size] {
    let mut out = [0u8; Size];
    out.copy_from_slice(&sha2::Sha512::digest(data));
    out
}

/// Sum384 returns the SHA384 checksum of the data.
pub fn Sum384(data: &[u8]) -> [u8; Size384] {
    let mut out = [0u8; Size384];
    out.copy_from_slice(&sha2::Sha384::digest(data));
    out
}

/// Sum512_224 returns the Sum512/224 checksum of the data.
pub fn Sum512_224(data: &[u8]) -> [u8; Size224] {
    let mut out = [0u8; Size224];
    out.copy_from_slice(&sha2::Sha512_224::digest(data));
    out
}

/// Sum512_256 returns the Sum512/256 checksum of the data.
pub fn Sum512_256(data: &[u8]) -> [u8; Size256] {
    let mut out = [0u8; Size256];
    out.copy_from_slice(&sha2::Sha512_256::digest(data));
    out
}

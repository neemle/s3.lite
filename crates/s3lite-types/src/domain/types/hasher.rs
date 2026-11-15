//! PORT OF go-src/cmd/hasher.go (49 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use md5::Md5;
use crate::internal::hash::sha256;

// getSHA256Hash returns SHA-256 hash in hex encoding of given data.
pub fn getSHA256Hash(data: &[u8]) -> String {
    return hex::encode(getSHA256Sum(data));
}

// getSHA256Hash returns SHA-256 sum of given data.
pub fn getSHA256Sum(data: &[u8]) -> Vec<u8> {
    use sha2::Digest;
    let mut hash = sha256::New();
    hash.update(data);
    return hash.finalize().to_vec();
}

// getMD5Sum returns MD5 sum of given data.
pub fn getMD5Sum(data: &[u8]) -> Vec<u8> {
    use md5::Digest;
    let mut hash = Md5::new();
    hash.update(data);
    return hash.finalize().to_vec();
}

// getMD5Hash returns MD5 hash in hex encoding of given data.
pub fn getMD5Hash(data: &[u8]) -> String {
    return hex::encode(getMD5Sum(data));
}

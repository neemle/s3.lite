//! PORT OF go-src/cmd/hasher.go (49 lines)
#![warn(unused_must_use)]
use md5::Md5;
use crate::internal::hash::sha256;

// getSHA256Hash returns SHA-256 hash in hex encoding of given data.
pub fn get_sha256_hash(data: &[u8]) -> String {
    hex::encode(get_sha256_sum(data))
}

// getSHA256Hash returns SHA-256 sum of given data.
pub(crate) fn get_sha256_sum(data: &[u8]) -> Vec<u8> {
    use sha2::Digest;
    let mut hash = sha256::new();
    hash.update(data);
    hash.finalize().to_vec()
}

// getMD5Sum returns MD5 sum of given data.
pub(crate) fn get_md5_sum(data: &[u8]) -> Vec<u8> {
    use md5::Digest;
    let mut hash = Md5::new();
    hash.update(data);
    hash.finalize().to_vec()
}

// getMD5Hash returns MD5 hash in hex encoding of given data.
pub fn get_md5_hash(data: &[u8]) -> String {
    hex::encode(get_md5_sum(data))
}

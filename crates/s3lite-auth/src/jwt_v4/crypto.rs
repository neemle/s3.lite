/// Hash identifies a cryptographic hash function (Go: crypto.Hash): the ones JWT signatures use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
    Sha3_256,
    Sha3_384,
    Sha3_512,
}

pub const SHA256: Hash = Hash::Sha256;
pub const SHA384: Hash = Hash::Sha384;
pub const SHA512: Hash = Hash::Sha512;
pub const SHA3_256: Hash = Hash::Sha3_256;
pub const SHA3_384: Hash = Hash::Sha3_384;
pub const SHA3_512: Hash = Hash::Sha3_512;

impl Hash {
    /// Sum hashes data.
    pub fn sum(&self, data: &[u8]) -> Vec<u8> {
        use sha2::Digest as _;
        match self {
            Hash::Sha256 => sha2::Sha256::digest(data).to_vec(),
            Hash::Sha384 => sha2::Sha384::digest(data).to_vec(),
            Hash::Sha512 => sha2::Sha512::digest(data).to_vec(),
            Hash::Sha3_256 => sha3::Sha3_256::digest(data).to_vec(),
            Hash::Sha3_384 => sha3::Sha3_384::digest(data).to_vec(),
            Hash::Sha3_512 => sha3::Sha3_512::digest(data).to_vec(),
        }
    }
}
#[cfg(test)]
#[path = "crypto_tests.rs"]
mod crypto_tests;

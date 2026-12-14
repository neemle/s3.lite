//! Values the stored formats fix, pinned here: the crate keeps its own names for them to itself.
use s3lite_types::cmd::{ChecksumAlgo, ErasureAlgo, VersionType};

pub const COMPRESSION_ALGORITHM_V1: &str = "golang/snappy/LZ77";
pub const DATA_USAGE_CACHE_VER_CURRENT: u8 = 8;
pub const DATA_USAGE_CACHE_VER_V1: u8 = 1;
pub const DATA_USAGE_CACHE_VER_V2: u8 = 2;
pub const DATA_USAGE_CACHE_VER_V3: u8 = 3;
pub const DATA_USAGE_CACHE_VER_V4: u8 = 4;
pub const DATA_USAGE_CACHE_VER_V5: u8 = 5;
pub const DATA_USAGE_CACHE_VER_V6: u8 = 6;
pub const DATA_USAGE_CACHE_VER_V7: u8 = 7;
pub const DATA_USAGE_CACHE_VER_V9: u8 = 9;
pub const ERASURE_ALGORITHM: &str = "rs-vandermonde";
pub const HTTPS_SCHEME: &str = "https";
pub const HTTP_SCHEME: &str = "http";
pub const INVALID_CHECKSUM_ALGO: ChecksumAlgo = ChecksumAlgo(0);
pub const INVALID_ERASURE_ALGO: ErasureAlgo = ErasureAlgo(0);
pub const INVALID_VERSION_TYPE: VersionType = VersionType(0);
pub const LAST_CHECKSUM_ALGO: ChecksumAlgo = ChecksumAlgo(2);
pub const LAST_ERASURE_ALGO: ErasureAlgo = ErasureAlgo(2);
pub const LAST_VERSION_TYPE: VersionType = VersionType(4);
pub const XL_HEADER: [u8; 4] = [b'X', b'L', b'2', b' '];
pub const XL_HEADER_VERSION: u8 = 3;

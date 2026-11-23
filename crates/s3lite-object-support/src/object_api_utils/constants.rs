use s3lite_s2 as s2;
use std::sync::LazyLock;
use crate::object_api_utils::compress_options::platform_compress_options;

// Pad Encrypted+Compressed files to a multiple of this.
pub(crate) const COMP_PAD_ENCRYPTED: usize = 256;

// Disable compressed file indices below this size
pub const COMP_MIN_INDEX_SIZE: i64 = 8 << 20;

// compressOpts are the options for writing compressed data.
// func init(): on amd64 we have assembly and can use stronger compression.
pub static COMPRESS_OPTS: LazyLock<Vec<s2::WriterOption>> = LazyLock::new(platform_compress_options);

// compressSelfTest performs a self-test to ensure that compression
// algorithms completes a roundtrip. If any algorithm
// produces an incorrect checksum it fails with a hard error.
//
// compressSelfTest tries to catch any issue in the compression implementation
// early instead of silently corrupting data.
pub(super) const SELF_TEST_ERROR: &str = "compress: error on self-test";

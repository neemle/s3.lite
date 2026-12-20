//! The sums the tests of the drive record for the files they write.

use s3lite_stored_model::WholeFileDigest;
use s3lite_v1_shards::whole_file_sum;

/// The SHA256 sum of `bytes`, as the metadata of an older object records it.
pub(crate) fn sha256_of(bytes: &[u8]) -> Vec<u8> {
    whole_file_sum(WholeFileDigest::Sha256, bytes)
}

//! The names of the hashes of a whole shard file: those the metadata of the original server records and those of the shard
//! format. The sums are pinned by the vectors of `s3lite-v1-shards`.

use s3lite_stored_model::WholeFileDigest;
use s3lite_types::reloc::erasure::{BLAKE2B512, HIGHWAY_HASH256, SHA256, bitrot_algorithm_from_string};

const ALGORITHMS: [(s3lite_types::reloc::erasure::BitrotAlgorithm, WholeFileDigest); 3] = [
    (SHA256, WholeFileDigest::Sha256),
    (BLAKE2B512, WholeFileDigest::Blake2b512),
    (HIGHWAY_HASH256, WholeFileDigest::HighwayHash256),
];

#[test]
fn both_name_the_digests_alike() {
    for (algorithm, digest) in ALGORITHMS {
        assert_eq!(digest.name(), algorithm.string());
        assert_eq!(WholeFileDigest::of_name(&algorithm.string()), Some(digest));
        assert_eq!(bitrot_algorithm_from_string(digest.name()), algorithm);
    }
}

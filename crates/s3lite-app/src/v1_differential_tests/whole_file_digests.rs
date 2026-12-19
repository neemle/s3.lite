//! The hashes of a whole shard file: the digests of the original server's bitrot code and those of the shard format.

use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::WholeFileDigest;
use s3lite_types::reloc::erasure::{BLAKE2B512, HIGHWAY_HASH256, SHA256, bitrot_algorithm_from_string};
use s3lite_v1_shards::V1Shards;

const ALGORITHMS: [(s3lite_types::reloc::erasure::BitrotAlgorithm, WholeFileDigest); 3] = [
    (SHA256, WholeFileDigest::Sha256),
    (BLAKE2B512, WholeFileDigest::Blake2b512),
    (HIGHWAY_HASH256, WholeFileDigest::HighwayHash256),
];

fn input(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i * 13 + i / 97) as u8).collect()
}

#[test]
fn both_hash_a_whole_file_alike_in_one_piece_and_in_pieces() {
    for (algorithm, digest) in ALGORITHMS {
        for length in [0, 1, 31, 32, 33, 63, 64, 65, 127, 128, 129, 1000, 70_000] {
            let data = input(length);
            let mut old = algorithm.new();
            old.write_from(&data).unwrap();
            let mut new = V1Shards.digest(digest);
            new.update(&data[..length / 3]);
            new.update(&data[length / 3..]);
            assert_eq!(new.sum(), old.sum(&[]), "{digest:?} {length}");
        }
    }
}

#[test]
fn both_restart_after_a_reset_and_keep_the_sum_of_a_running_hash() {
    for (algorithm, digest) in ALGORITHMS {
        let mut old = algorithm.new();
        let mut new = V1Shards.digest(digest);
        old.write_from(b"first").unwrap();
        new.update(b"first");
        assert_eq!(new.sum(), old.sum(&[]));
        old.reset();
        new.reset();
        old.write_from(b"second").unwrap();
        new.update(b"second");
        assert_eq!(new.sum(), old.sum(&[]));
    }
}

#[test]
fn both_name_the_digests_alike() {
    for (algorithm, digest) in ALGORITHMS {
        assert_eq!(digest.name(), algorithm.string());
        assert_eq!(WholeFileDigest::of_name(&algorithm.string()), Some(digest));
        assert_eq!(bitrot_algorithm_from_string(digest.name()), algorithm);
    }
}

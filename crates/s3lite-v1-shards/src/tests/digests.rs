//! The hashes of a whole shard file, the way metadata of older objects names them.

use crate::V1Shards;
use crate::bitrot;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::WholeFileDigest;

const ALL: [WholeFileDigest; 3] = [WholeFileDigest::Sha256, WholeFileDigest::Blake2b512, WholeFileDigest::HighwayHash256];

fn sum_of(which: WholeFileDigest, pieces: &[&[u8]]) -> Vec<u8> {
    let mut digest = V1Shards.digest(which);
    for piece in pieces {
        digest.update(piece);
    }
    digest.sum()
}

#[test]
fn the_digests_of_the_empty_and_the_short_input_are_the_published_ones() {
    let sha256_abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let blake2b_abc = concat!(
        "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc95",
        "18d38aa8dbf1925ab92386edd4009923"
    );
    let hex = |bytes: Vec<u8>| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    assert_eq!(hex(sum_of(WholeFileDigest::Sha256, &[b"abc"])), sha256_abc);
    assert_eq!(hex(sum_of(WholeFileDigest::Blake2b512, &[b"abc"])), blake2b_abc);
    assert_eq!(
        hex(sum_of(WholeFileDigest::Sha256, &[])),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn the_highway_digest_is_the_hash_of_a_block_with_the_same_key() {
    let data = b"a whole shard file of older objects";
    assert_eq!(sum_of(WholeFileDigest::HighwayHash256, &[data]), bitrot::hash(data).to_vec());
}

#[test]
fn the_sum_of_bytes_is_the_sum_of_a_digest_fed_with_them() {
    let data: Vec<u8> = (0..300u32).map(|i| (i * 11 % 241) as u8).collect();
    for which in ALL {
        assert_eq!(crate::whole_file_sum(which, &data), sum_of(which, &[&data]), "{which:?}");
    }
}

#[test]
fn pieces_in_any_cut_give_the_hash_of_the_whole() {
    let data: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
    for which in ALL {
        let whole = sum_of(which, &[&data]);
        for cut in [0, 1, 31, 32, 33, 500, 999, 1000] {
            assert_eq!(sum_of(which, &[&data[..cut], &data[cut..]]), whole, "{which:?} cut at {cut}");
        }
    }
}

#[test]
fn a_sum_leaves_the_running_hash_and_a_reset_forgets_the_bytes() {
    for which in ALL {
        let mut digest = V1Shards.digest(which);
        digest.update(b"abc");
        assert_eq!(digest.sum(), digest.sum(), "{which:?}");
        digest.update(b"def");
        assert_eq!(digest.sum(), sum_of(which, &[b"abcdef"]), "{which:?}");
        digest.reset();
        assert_eq!(digest.sum(), sum_of(which, &[]), "{which:?}");
        digest.update(b"abc");
        assert_eq!(digest.sum(), sum_of(which, &[b"abc"]), "{which:?}");
    }
}

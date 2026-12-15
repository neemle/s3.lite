//! Which set holds a name and which shard each drive of the set holds, uncleaned names included.

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_sets::{crc_hash_mod, hash_key, set_index, sip_hash_mod};
use s3lite_stored_model::{SetHash, SetPlacement};
use s3lite_types::cmd::new_file_info;
use s3lite_v1_shards::V1Shards;

const DEPLOYMENT: [u8; 16] = [9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 11, 12, 13, 14, 15, 16];
const NAMES: [&str; 10] = [
    "a",
    "a/b",
    "a//b",
    "a/./b",
    "a/x/../b",
    "../x",
    "../../x",
    "/a",
    "dir__XLDIR__",
    "uni/ünï/файл.txt",
];

fn new_set(hash: SetHash, name: &str, sets: usize) -> Option<i32> {
    let placement = SetPlacement {
        hash,
        deployment: DEPLOYMENT,
        sets,
    };
    let set = V1Shards.set_of(name.as_bytes(), &placement);
    set.ok().map(|set| set as i32)
}

/// The set by both set hashes, as the server computes it and as the crate does.
fn sets_of(name: &str, sets: usize) -> ([Option<i32>; 2], [Option<i32>; 2]) {
    let cardinality = sets as i32;
    let sip = sip_hash_mod(name, cardinality, DEPLOYMENT);
    let crc = crc_hash_mod(name, cardinality);
    let new = [SetHash::SipHash, SetHash::Crc32].map(|hash| new_set(hash, name, sets));
    ([Some(sip), Some(crc)], new)
}

#[test]
fn both_put_every_name_into_the_same_set() {
    for name in NAMES.into_iter().chain(["", "dir/"]) {
        for sets in (1..=16).chain([1000]) {
            let (old, new) = sets_of(name, sets);
            assert_eq!(new, old, "{name:?} {sets}");
        }
    }
}

/// What the running server calls: the algorithm name of the format record, answered by the crate.
#[test]
fn the_wired_set_computation_answers_like_the_one_it_replaces() {
    for algo in ["CRCMOD", "SIPMOD", "SIPMOD+PARITY", "XXHASH", ""] {
        for (name, sets) in NAMES.into_iter().flat_map(|name| [0, 1, 7, 16].map(|sets| (name, sets))) {
            let expected = hash_key(algo, name, sets, DEPLOYMENT);
            let wired = set_index(&V1Shards, algo, name, sets, DEPLOYMENT);
            assert_eq!(wired, expected, "{algo} {name:?} {sets}");
        }
    }
}

/// The server answers a pool without sets with -1, the crate with an error.
#[test]
fn neither_places_a_name_in_a_pool_without_sets() {
    assert_eq!(sip_hash_mod("a", 0, DEPLOYMENT), -1);
    assert_eq!(new_set(SetHash::SipHash, "a", 0), None);
}

fn old_distribution(name: &str, drives: usize) -> Vec<usize> {
    let object = path_join(&["bucket", name]);
    new_file_info(&object, drives as isize, 0).erasure.distribution
}

fn new_distribution(name: &str, drives: usize) -> Vec<usize> {
    let shards = V1Shards.distribution("bucket", name.as_bytes(), drives).unwrap();
    shards.into_iter().map(usize::from).collect()
}

#[test]
fn both_spread_the_shards_of_a_name_over_the_drives_alike() {
    for name in NAMES {
        for drives in 1..=16 {
            let expected = old_distribution(name, drives);
            assert_eq!(new_distribution(name, drives), expected, "{name} {drives}");
        }
    }
}

#[test]
fn both_keep_a_trailing_slash_in_the_distribution_path() {
    for name in ["dir/", "a/b/", "a/x/../b/"] {
        for drives in 1..=16 {
            assert_eq!(new_distribution(name, drives), old_distribution(name, drives), "{name} {drives}");
        }
    }
}

/// The configuration keeps a set at 16 drives; the distribution of both takes any count a shard number can name.
#[test]
fn both_spread_the_shards_over_sets_beyond_sixteen_drives_alike() {
    for name in ["a", "dir/", "a/x/../b"] {
        for drives in [17, 32, 100, 255] {
            assert_eq!(new_distribution(name, drives), old_distribution(name, drives), "{name} {drives}");
        }
    }
}

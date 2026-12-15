//! Which set holds a name and which shard each drive of the set holds, uncleaned names included.
//!
//! The set of a name is pinned to the values the replaced server code gave (SipHash-2-4 keyed by the deployment, or
//! the CRC-32 of the name, reduced to the number of sets), computed once with an independent implementation of both.

use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_sets::set_index;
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

/// The names of `NAMES`, then the empty name and a folder name: the set by SipHash and by CRC-32 over each number of sets.
const SET_NAMES: [&str; 12] = ["a", "a/b", "a//b", "a/./b", "a/x/../b", "../x", "../../x", "/a", "dir__XLDIR__", "uni/ünï/файл.txt", "", "dir/"];
const PINNED_SETS: [(i32, [(i32, i32); 12]); 4] = [
    (1, [(0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)]),
    (7, [(4, 4), (0, 2), (0, 6), (4, 0), (5, 6), (6, 4), (6, 1), (0, 3), (5, 4), (2, 6), (0, 0), (1, 4)]),
    (16, [(10, 3), (0, 12), (10, 14), (4, 11), (0, 14), (7, 8), (12, 8), (13, 12), (12, 4), (3, 8), (12, 0), (5, 10)]),
    (1000, [(882, 907), (152, 708), (210, 806), (340, 139), (256, 294), (295, 760), (780, 312), (685, 292), (284, 164), (931, 984), (932, 0), (781, 674)]),
];

/// What the running server calls: the algorithm name of the format record, answered by the crate.
#[test]
fn the_wired_set_computation_places_every_name_where_the_replaced_one_did() {
    for (sets, expected) in PINNED_SETS {
        for (name, (sip, crc)) in SET_NAMES.into_iter().zip(expected) {
            for algo in ["SIPMOD", "SIPMOD+PARITY"] {
                assert_eq!(set_index(&V1Shards, algo, name, sets, DEPLOYMENT), sip, "{algo} {name:?} {sets}");
            }
            assert_eq!(set_index(&V1Shards, "CRCMOD", name, sets, DEPLOYMENT), crc, "CRCMOD {name:?} {sets}");
        }
    }
}

/// A name of no set: an algorithm the format does not know, or a pool without sets.
#[test]
fn no_set_holds_a_name_of_an_unknown_algorithm_or_in_a_pool_without_sets() {
    for algo in ["XXHASH", ""] {
        assert_eq!(set_index(&V1Shards, algo, "a", 16, DEPLOYMENT), -1, "{algo:?}");
    }
    for algo in ["CRCMOD", "SIPMOD", "SIPMOD+PARITY"] {
        for sets in [0, -1] {
            assert_eq!(set_index(&V1Shards, algo, "a", sets, DEPLOYMENT), -1, "{algo} {sets}");
        }
    }
    let placement = SetPlacement { hash: SetHash::SipHash, deployment: DEPLOYMENT, sets: 0 };
    assert!(V1Shards.set_of(b"a", &placement).is_err());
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

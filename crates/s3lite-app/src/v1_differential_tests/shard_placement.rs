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
/// The names the set is pinned for, the empty name and a folder name among them: the set by SipHash and by CRC-32 over each number of sets.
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

/// The names and the drive counts the first drive of the distribution is pinned for.
const DISTRIBUTION_NAMES: [&str; 13] = [
    "a", "a/b", "a//b", "a/./b", "a/x/../b", "../x", "../../x", "/a", "dir__XLDIR__", "uni/ünï/файл.txt", "dir/", "a/b/", "a/x/../b/",
];
/// The configuration keeps a set at 16 drives; the distribution takes any count a shard number can name.
const DRIVE_COUNTS: [usize; 6] = [1, 4, 7, 16, 100, 255];

/// Where each name starts its distribution: the CRC-32 of `bucket/name`, cleaned, over the drive count, computed once
/// with an independent implementation of the rules the replaced code applied (a final slash of the name stays).
const PINNED_STARTS: [[usize; 6]; 13] = [
    [0, 1, 1, 5, 97, 157],
    [0, 2, 2, 6, 86, 231],
    [0, 2, 2, 6, 86, 231],
    [0, 2, 2, 6, 86, 231],
    [0, 2, 2, 6, 86, 231],
    [0, 3, 1, 3, 23, 3],
    [0, 0, 4, 8, 60, 30],
    [0, 1, 1, 5, 97, 157],
    [0, 0, 2, 0, 20, 170],
    [0, 0, 0, 4, 76, 96],
    [0, 3, 0, 3, 27, 162],
    [0, 2, 0, 2, 42, 142],
    [0, 2, 0, 2, 42, 142],
];

fn new_distribution(name: &str, drives: usize) -> Vec<usize> {
    let shards = V1Shards.distribution("bucket", name.as_bytes(), drives).unwrap();
    shards.into_iter().map(usize::from).collect()
}

/// The shards in turn from the one after the start: the drive at `start + 1` holds the first shard.
fn rotation(start: usize, drives: usize) -> Vec<usize> {
    (1..=drives).map(|i| 1 + (start + i) % drives).collect()
}

#[test]
fn the_shards_of_a_name_are_spread_over_the_drives_as_the_replaced_code_did() {
    for (name, starts) in DISTRIBUTION_NAMES.into_iter().zip(PINNED_STARTS) {
        for (drives, start) in DRIVE_COUNTS.into_iter().zip(starts) {
            assert_eq!(new_distribution(name, drives), rotation(start, drives), "{name} {drives}");
        }
    }
}

#[test]
fn the_default_distribution_of_a_new_file_info_is_the_drives_in_order() {
    let object = path_join(&["bucket", "a"]);
    assert_eq!(new_file_info(&object, 3, 2).erasure.distribution, [1, 2, 3, 4, 5]);
}

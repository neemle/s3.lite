use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MergeRule, ShardCounts, VersionEntry, VersionKind};

use super::support::{TIME, codec, marker, object, sealed, wrap};

fn entry(id: u8, time: i64, fingerprint: u8) -> VersionEntry {
    let mut built = sealed(wrap(object(id, time)));
    built.fingerprint = [fingerprint; 4];
    built
}

fn counted(id: u8, time: i64, fingerprint: u8, data: u8) -> VersionEntry {
    VersionEntry {
        shards: ShardCounts { parity: 1, data },
        ..entry(id, time, fingerprint)
    }
}

fn merged(lists: &[&[VersionEntry]], quorum: usize, strict: bool, wanted: usize) -> Vec<VersionEntry> {
    codec().merge(lists, MergeRule { quorum, strict, wanted })
}

#[test]
fn too_few_lists_give_nothing_and_one_list_is_returned() {
    let only = [entry(1, TIME, 1)];
    assert!(merged(&[&only, &only], 3, false, 0).is_empty());
    assert_eq!(merged(&[&only], 0, false, 0), only);
}

#[test]
fn a_version_on_too_few_drives_is_dropped() {
    let long = [entry(2, TIME + 1, 2), entry(1, TIME, 1)];
    let short = [entry(1, TIME, 1)];
    assert_eq!(merged(&[&long, &short, &short], 2, false, 0), short);
    assert_eq!(merged(&[&long, &long, &short], 2, false, 0), long);
    assert!(merged(&[&long, &[], &[]], 2, false, 0).is_empty());
}

#[test]
fn a_strict_merge_depends_on_which_header_orders_first() {
    let held = [entry(1, TIME, 5)];
    let before = [entry(1, TIME, 9)];
    assert!(merged(&[&held, &held, &before], 2, true, 0).is_empty());
    let after = [entry(1, TIME, 3)];
    assert_eq!(merged(&[&held, &held, &after], 2, true, 0), held);
}

#[test]
fn a_loose_match_counts_and_the_first_in_order_stands() {
    let older = [entry(1, TIME, 1)];
    let newer = [entry(1, TIME + 1, 2)];
    assert_eq!(merged(&[&older, &newer], 2, false, 0), newer);
    assert_eq!(merged(&[&newer, &older], 2, false, 0), newer);
    assert_eq!(merged(&[&older, &newer, &older], 3, false, 0), newer);
}

#[test]
fn headers_of_one_id_that_do_not_match_are_counted_by_group() {
    let two = [counted(1, TIME, 1, 2)];
    let four = [counted(1, TIME, 2, 4)];
    assert_eq!(merged(&[&two, &four, &two], 2, false, 0), two);
    assert!(merged(&[&two, &two, &four], 2, false, 0).is_empty());
    assert!(merged(&[&two, &four, &[]], 2, false, 0).is_empty());
}

#[test]
fn another_type_under_the_same_id_is_outvoted() {
    let object = [entry(1, TIME, 1)];
    let gone = [sealed(marker(1, TIME))];
    assert_eq!(merged(&[&object, &gone, &object], 2, false, 0), object);
    assert_eq!(gone[0].version.kind(), VersionKind::DeleteMarker);
}

#[test]
fn single_null_versions_are_recounted() {
    let older = [entry(0, TIME, 1)];
    let newer = [entry(0, TIME + 1, 1)];
    for strict in [false, true] {
        assert_eq!(merged(&[&older, &older, &newer], 2, strict, 0), older);
        assert!(merged(&[&older, &older, &newer], 3, strict, 0).is_empty());
    }
}

#[test]
fn null_versions_of_different_layouts_are_recounted_by_the_wider_one() {
    let narrow = [counted(0, TIME, 1, 2)];
    let wide = [counted(0, TIME, 1, 4)];
    assert_eq!(merged(&[&narrow, &wide], 2, false, 0), Vec::new());
    assert_eq!(merged(&[&narrow, &wide, &wide], 2, false, 0), wide);
}

#[test]
fn a_wanted_count_copies_the_rest_of_the_first_list() {
    let mut free = entry(9, TIME + 2, 9);
    free.flags.free_version = true;
    let first = [free.clone(), entry(2, TIME + 1, 2), entry(1, TIME, 1)];
    let second = [free, entry(2, TIME + 1, 2)];
    assert_eq!(merged(&[&first, &second], 2, false, 1), first);
    assert_eq!(merged(&[&first, &second], 2, false, 0).len(), 2);
}

#[test]
fn the_same_id_is_not_listed_twice() {
    let first = [entry(1, TIME, 1), entry(2, TIME - 1, 2)];
    let second = [entry(2, TIME + 1, 2), entry(1, TIME, 1), entry(2, TIME - 1, 2)];
    let output = merged(&[&first, &second, &second], 2, false, 0);
    let ids: Vec<u8> = output.iter().map(|found| found.version.id().0[0]).collect();
    assert_eq!(ids, vec![2, 1]);
}

#[test]
fn among_equal_groups_the_header_that_orders_first_stands() {
    let (low, high, middle) = ([entry(1, TIME, 1)], [entry(1, TIME, 9)], [entry(1, TIME, 5)]);
    assert_eq!(merged(&[&low, &high, &middle], 1, false, 0), high);
}

#[test]
fn equal_groups_of_different_layouts_reach_no_quorum() {
    let (narrow, wide) = ([counted(0, TIME, 1, 2)], [counted(0, TIME, 1, 4)]);
    let later = [counted(0, TIME + 1, 1, 2)];
    for lists in [[&wide, &narrow], [&wide, &later], [&later, &wide]] {
        assert!(merged(&[lists[0], lists[1]], 2, false, 0).is_empty());
    }
    assert!(merged(&[&narrow, &wide], 2, true, 0).is_empty());
}

#[test]
fn other_single_entries_are_not_recounted() {
    let mut free = entry(0, TIME, 1);
    free.flags.free_version = true;
    let plain = [entry(0, TIME - 1, 1)];
    let others = [
        [free],
        [entry(1, TIME, 1)],
        [sealed(marker(0, TIME))],
        [counted(0, TIME, 1, 4)],
    ];
    for other in &others {
        assert!(merged(&[&plain, other, &[]], 3, false, 0).is_empty());
    }
    let uncounted = [VersionEntry {
        shards: ShardCounts::default(),
        ..entry(0, TIME, 1)
    }];
    assert_eq!(merged(&[&uncounted, &others[3]], 2, false, 0).len(), 1);
}

#[test]
fn null_versions_of_three_times_reach_no_quorum_of_three() {
    let lists: Vec<[VersionEntry; 1]> = (0..3).map(|time| [entry(0, TIME - time, 1)]).collect();
    for strict in [false, true] {
        assert!(merged(&[&lists[0], &lists[1], &lists[2]], 3, strict, 0).is_empty());
    }
}

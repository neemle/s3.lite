use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_erasure::cmd::{
    MetaTarget, TIME_SENTINEL, VersionSource, disk_count, object_part_index,
    object_part_index_nums, pick_valid_file_info, read_all_file_info, reduce_common_data_dir,
    reduce_common_versions, shuffle_disks_and_parts_metadata,
    shuffle_disks_and_parts_metadata_by_index, shuffle_parts_metadata, write_all_metadata,
    write_unique_file_info,
};
use s3lite_errkit::ErrMatch;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    FileInfo, InsufficientReadQuorum, ObjectPartInfo, RQErrType, RQ_INCONSISTENT_META,
    RQ_INSUFFICIENT_ONLINE_DRIVES, new_file_info,
};
use s3lite_types::domain::types::ErasureError;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::sync::Arc;
use crate::metadata::copies_quorum::{positions, trio};
use crate::metadata::trio::Trio;

#[test]
fn an_inconsistent_copy_sends_the_placement_back_to_the_distribution() {
    type Damage = Box<dyn Fn(&mut Trio)>;
    let cases: Vec<(&str, Damage, Vec<Option<usize>>)> = vec![
        ("a drive that is not there", Box::new(|trio: &mut Trio| trio.disks[1] = None), vec![None, Some(2), Some(0)]),
        ("an invalid copy is skipped", Box::new(|trio: &mut Trio| trio.metas[2] = FileInfo::default()), vec![Some(1), None, Some(0)]),
        ("an older xl.meta format is skipped", Box::new(|trio: &mut Trio| trio.metas[0].xlv1 = true), vec![Some(1), Some(2), None]),
        (
            "a copy whose index is not its slot is placed by the distribution",
            Box::new(|trio: &mut Trio| trio.metas[0].erasure.index = 2),
            vec![Some(1), Some(2), Some(0)],
        ),
        (
            "a new object takes every copy as it is",
            Box::new(|trio: &mut Trio| {
                trio.metas[2] = FileInfo::default();
                trio.metas[0].xlv1 = true;
                trio.file_info.mod_time = Timestamp::default();
            }),
            vec![Some(1), Some(2), Some(0)],
        ),
    ];
    for (name, damage, want) in cases {
        let mut trio = trio("shuffle-distribution");
        damage(&mut trio);
        let (by_index, _) = shuffle_disks_and_parts_metadata_by_index(&trio.disks, &trio.metas, &trio.file_info);
        let (by_distribution, shuffled_metas) = shuffle_disks_and_parts_metadata(&trio.disks, &trio.metas, &trio.file_info);
        assert_eq!(positions(&trio.disks, &by_distribution), want, "{name}");
        assert_eq!(positions(&trio.disks, &by_index), want, "{name}: the placement by index gave way to the distribution");
        assert_eq!(shuffled_metas.len(), 3);
    }
}

#[test]
fn metadata_is_shuffled_like_the_disks() {
    let trio = trio("shuffle-metas");
    let shuffled = shuffle_parts_metadata(&trio.metas, &[3, 1, 2]);
    assert_eq!(shuffled.iter().map(|meta| meta.erasure.index).collect::<Vec<_>>(), vec![1, 2, 3]);
}

fn signature(value: u64, tail: &[u8]) -> Vec<u8> {
    let mut versions = value.to_be_bytes().to_vec();
    versions.extend_from_slice(tail);
    versions
}

#[test]
fn the_version_signature_of_the_most_drives_wins_when_it_has_the_write_quorum() {
    let (first, second, other) = (signature(1, b"first"), signature(1, b"second"), signature(2, b"x"));
    let drives = vec![first.clone(), other.clone(), second, vec![1, 2, 3], Vec::new()];
    assert_eq!(reduce_common_versions(&drives, 2), first, "the first drive that has the signature");
    assert!(reduce_common_versions(&drives, 3).is_empty(), "two drives are no quorum of three");
    assert!(reduce_common_versions(&[other.clone(), signature(3, b"y")], 2).is_empty(), "two different signatures");
    assert!(reduce_common_versions(&[], 1).is_empty());
    assert_eq!(reduce_common_versions(&[other.clone()], 1), other);
}

#[test]
fn the_data_dir_of_the_most_drives_wins_when_it_has_the_write_quorum() {
    let dirs: Vec<String> = ["dir-a", "dir-b", "dir-a"].iter().map(ToString::to_string).collect();
    assert_eq!(reduce_common_data_dir(&dirs, 2), "dir-a");
    assert_eq!(reduce_common_data_dir(&dirs, 3), "", "no quorum of three");
    assert_eq!(reduce_common_data_dir(&[], 1), "");
}

#[test]
fn parts_are_found_by_their_number() {
    let parts: Vec<ObjectPartInfo> = [1usize, 3, 5].iter().map(|number| ObjectPartInfo { number: *number, ..Default::default() }).collect();
    assert_eq!(object_part_index(&parts, 3), 1);
    assert_eq!(object_part_index(&parts, 4), -1);
    assert_eq!(object_part_index_nums(&[1, 0, 5], 5), 2);
    assert_eq!(object_part_index_nums(&[1, 0, 5], 0), -1, "a zero is no part number");
    assert_eq!(object_part_index_nums(&[1, 0, 5], 7), -1);
}

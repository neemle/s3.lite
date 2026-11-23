//! The xl.meta copies of an object across the drives of a set: which copies agree in quorum, how they are written to and
//! read from real drives (with the revert of a failed write quorum), the shuffles by distribution and the common values
//! of per-drive answers.
use crate::common::{Drive, apis, ctx, open_drives, version_of};
use s3lite_erasure::cmd::{
    disk_count, object_part_index, object_part_index_nums, pick_valid_file_info, read_all_file_info, reduce_common_data_dir,
    reduce_common_versions, shuffle_disks_and_parts_metadata, shuffle_disks_and_parts_metadata_by_index, shuffle_parts_metadata,
    write_all_metadata, write_unique_file_info, MetaTarget, VersionSource, TIME_SENTINEL,
};
use s3lite_errkit::ErrMatch;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    new_file_info, FileInfo, InsufficientReadQuorum, ObjectPartInfo, RQErrType, StorageError as SE, RQ_INCONSISTENT_META,
    RQ_INSUFFICIENT_ONLINE_DRIVES,
};
use s3lite_types::domain::types::ErasureError;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::sync::Arc;

const BUCKET: &str = "bucket";

fn timestamp_at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).unwrap()
}

/// Six valid copies of the same version, the way the drives of a 4+2 set hold them.
fn copies() -> Vec<FileInfo> {
    (0..6)
        .map(|index| {
            let mut copy = version_of("obj", 100, 1000);
            copy.erasure.index = index + 1;
            copy
        })
        .collect()
}

fn read_quorum_type(error: &anyhow::Error) -> RQErrType {
    error.downcast_ref::<InsufficientReadQuorum>().expect("a read quorum error").type_
}

#[test]
fn a_read_quorum_below_one_is_refused() {
    let error = pick_valid_file_info(&ctx(), &copies(), timestamp_at(1000), "", 0).unwrap_err();
    assert_eq!(read_quorum_type(&error), RQ_INSUFFICIENT_ONLINE_DRIVES);
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "{error:?}");
}

#[test]
fn copies_that_agree_in_quorum_decide_and_invalid_or_different_ones_do_not_vote() {
    let mut metas = copies();
    metas[0] = FileInfo::default();
    metas[1].parts[0].size = 999;
    let picked = pick_valid_file_info(&ctx(), &metas, timestamp_at(1000), "", 4).unwrap();
    assert_eq!(picked.parts[0].size, 100, "the four that agree");
    let error = pick_valid_file_info(&ctx(), &metas, timestamp_at(1000), "", 5).unwrap_err();
    assert_eq!(read_quorum_type(&error), RQ_INCONSISTENT_META);
    let error = pick_valid_file_info(&ctx(), &metas, timestamp_at(2000), "", 1).unwrap_err();
    assert_eq!(read_quorum_type(&error), RQ_INCONSISTENT_META, "no copy has the wanted mod time");
    let error = pick_valid_file_info(&ctx(), &[], timestamp_at(1000), "", 1).unwrap_err();
    assert_eq!(read_quorum_type(&error), RQ_INCONSISTENT_META, "no copy at all");
}

#[test]
fn an_etag_selects_the_copies_when_the_mod_times_are_unknown() {
    let mut metas = copies();
    for (index, copy) in metas.iter_mut().enumerate() {
        copy.mod_time = timestamp_at(1000 + index as i64);
    }
    assert!(pick_valid_file_info(&ctx(), &metas, TIME_SENTINEL.clone(), "etag-1", 4).is_ok(), "the etag matches all of them");
    for etag in ["other", ""] {
        let error = pick_valid_file_info(&ctx(), &metas, TIME_SENTINEL.clone(), etag, 1).unwrap_err();
        assert_eq!(read_quorum_type(&error), RQ_INCONSISTENT_META, "etag {etag:?}");
    }
    let error = pick_valid_file_info(&ctx(), &metas, timestamp_at(1000), "etag-1", 2).unwrap_err();
    assert_eq!(read_quorum_type(&error), RQ_INCONSISTENT_META, "only one copy has that mod time");
}

#[test]
fn the_successor_and_the_version_count_follow_the_copies_in_quorum() {
    let mut metas = copies();
    for (index, copy) in metas.iter_mut().enumerate() {
        copy.num_versions = if index < 4 { 7 } else { 9 };
        copy.successor_mod_time = timestamp_at(5000);
    }
    let picked = pick_valid_file_info(&ctx(), &metas, timestamp_at(1000), "", 4).unwrap();
    assert_eq!((picked.num_versions, picked.is_latest, picked.successor_mod_time), (7, false, timestamp_at(5000)));

    // without a successor the version is the latest one
    for copy in &mut metas {
        copy.successor_mod_time = Timestamp::default();
    }
    assert!(pick_valid_file_info(&ctx(), &metas, timestamp_at(1000), "", 4).unwrap().is_latest);

    // nothing in quorum: the first copy stays as it is found
    for (index, copy) in metas.iter_mut().enumerate() {
        copy.num_versions = if index < 3 { 7 } else { 9 };
        copy.successor_mod_time = timestamp_at(5000);
    }
    let picked = pick_valid_file_info(&ctx(), &metas, timestamp_at(1000), "", 4).unwrap();
    assert_eq!((picked.num_versions, picked.is_latest), (7, false));
}

#[test]
fn copies_that_differ_in_what_must_agree_do_not_vote_together() {
    let sealed_key = format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-S3-Sealed-Key");
    let compression = format!("{RESERVED_METADATA_PREFIX}compression");
    let tiered: fn(&mut FileInfo) = |copy| {
        copy.transition_status = "complete".to_string();
        copy.transition_tier = "tier-a".to_string();
        copy.transitioned_obj_name = "name-a".to_string();
        copy.transition_version_id = "version-a".to_string();
    };
    let mutations: Vec<(&str, Box<dyn Fn(&mut FileInfo)>)> = vec![
        ("part size", Box::new(|copy: &mut FileInfo| copy.parts[0].size += 1)),
        ("part number", Box::new(|copy: &mut FileInfo| copy.parts[0].number = 2)),
        ("erasure layout", Box::new(|copy: &mut FileInfo| copy.erasure.distribution.reverse())),
        ("legacy xl.meta", Box::new(|copy: &mut FileInfo| copy.xlv1 = true)),
        ("delete marker", Box::new(|copy: &mut FileInfo| copy.deleted = true)),
        ("zero byte object", Box::new(|copy: &mut FileInfo| copy.size = 0)),
        ("tiered object", Box::new(tiered)),
        ("encrypted object", Box::new(move |copy: &mut FileInfo| drop(copy.metadata.insert(sealed_key.clone(), "sealed".to_string())))),
        ("compressed object", Box::new(move |copy: &mut FileInfo| drop(copy.metadata.insert(compression.clone(), "s2".to_string())))),
    ];
    for (name, mutate) in mutations {
        let mut split = copies();
        split[..3].iter_mut().for_each(&mutate);
        let error = pick_valid_file_info(&ctx(), &split, timestamp_at(1000), "", 4).unwrap_err();
        assert_eq!(read_quorum_type(&error), RQ_INCONSISTENT_META, "{name}: three and three");
        assert!(pick_valid_file_info(&ctx(), &split, timestamp_at(1000), "", 3).is_ok(), "{name}: either half is in quorum 3");
        let mut all = copies();
        all.iter_mut().for_each(&mutate);
        assert!(pick_valid_file_info(&ctx(), &all, timestamp_at(1000), "", 4).is_ok(), "{name}: all six agree");
    }
}

async fn set_with_bucket(tag: &str) -> Vec<Drive> {
    let drives = open_drives(tag, 6);
    for drive in &drives {
        drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    }
    drives
}

fn target(quorum: i64) -> MetaTarget<'static> {
    MetaTarget { origbucket: "", bucket: BUCKET, prefix: "obj", quorum }
}

fn source(version_id: &str) -> VersionSource<'_> {
    VersionSource { origbucket: "", bucket: BUCKET, object: "obj", version_id, read_data: false, healing: false }
}

fn same_files() -> Vec<FileInfo> {
    (0..6).map(|_| version_of("obj", 100, 1000)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn metadata_written_to_every_drive_reads_back_with_the_index_of_its_drive() {
    let drives = set_with_bucket("meta-all").await;
    let disks = apis(&drives);
    let (written, error) = write_all_metadata(&ctx(), &disks, target(4), &same_files()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(disk_count(&written), 6);

    let (metas, errs) = read_all_file_info(&ctx(), &disks, &source("")).await;
    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    for (index, meta) in metas.iter().enumerate() {
        assert_eq!((meta.erasure.index, meta.size, meta.name.as_str()), (index + 1, 100, "obj"), "drive {index}");
    }
    let (healing, errs) = read_all_file_info(&ctx(), &disks, &VersionSource { healing: true, ..source("") }).await;
    assert!(errs.iter().all(Option::is_none), "{errs:?}");
    assert_eq!(healing.len(), 6);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_read_reports_drives_that_are_not_there_have_no_copy_or_no_such_version() {
    let drives = set_with_bucket("meta-read").await;
    let mut disks = apis(&drives);
    disks[4] = None;
    disks[5] = None;
    let (_, error) = write_all_metadata(&ctx(), &disks, target(4), &same_files()).await;
    assert!(error.is_none(), "four of six is the write quorum: {error:?}");

    let mut readable = apis(&drives);
    readable[0] = None;
    let (metas, errs) = read_all_file_info(&ctx(), &readable, &source("")).await;
    assert!(s3lite_errkit::has(errs[0].as_ref().unwrap(), &SE::DiskNotFound));
    assert!(errs[1..4].iter().all(Option::is_none));
    assert!(s3lite_errkit::has(errs[4].as_ref().unwrap(), &SE::FileNotFound), "the drive never got the copy: {:?}", errs[4]);
    assert!(metas[0].name.is_empty() && metas[4].name.is_empty(), "no copy, no metadata");
    assert_eq!(metas[1].name, "obj");

    let (_, errs) = read_all_file_info(&ctx(), &disks[..4], &source("0a1b2c3d-0000-4000-8000-000000000000")).await;
    assert!(errs.iter().all(Option::is_some), "no drive has that version: {errs:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_invalid_copy_is_not_written_and_the_write_quorum_still_counts_the_others() {
    let drives = set_with_bucket("meta-invalid").await;
    let disks = apis(&drives);
    let mut files = same_files();
    files[1] = FileInfo::default();
    let (written, error) = write_all_metadata(&ctx(), &disks, target(5), &files).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(disk_count(&written), 5);
    assert!(written[1].is_none(), "the drive that got no valid copy is not in the written set");
    assert!(!drives[1].path("bucket/obj/xl.meta").exists());
    assert!(drives[0].path("bucket/obj/xl.meta").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_write_quorum_takes_back_the_copies_of_write_all_but_not_of_write_unique() {
    for (revert, tag) in [(true, "meta-revert"), (false, "meta-unique")] {
        let drives = set_with_bucket(tag).await;
        let mut disks = apis(&drives);
        disks[3] = None;
        disks[4] = None;
        disks[5] = None;
        let files = same_files();
        let (written, error) = if revert {
            write_all_metadata(&ctx(), &disks, target(4), &files).await
        } else {
            write_unique_file_info(&ctx(), &disks, target(4), &files).await
        };
        assert!(ErasureError::WriteQuorum.matches(error.as_ref().expect("3 of 6 is below the write quorum 4")), "{error:?}");
        assert_eq!(disk_count(&written), 3, "the drives that took the copy are returned");
        for drive in &drives[..3] {
            assert_eq!(drive.path("bucket/obj/xl.meta").exists(), !revert, "revert={revert}");
        }
    }
}

/// Three drives of a 2+1 set that sit at the slots `[3, 1, 2]` (their erasure index) and the version they hold.
struct Trio {
    _drives: Vec<Drive>,
    disks: Vec<Option<Arc<dyn StorageAPI>>>,
    metas: Vec<FileInfo>,
    file_info: FileInfo,
}

fn trio(tag: &str) -> Trio {
    let drives = open_drives(tag, 3);
    let disks = apis(&drives);
    let distribution = vec![3usize, 1, 2];
    let metas: Vec<FileInfo> = distribution
        .iter()
        .map(|slot| {
            let mut meta = new_file_info("obj", 2, 1);
            meta.erasure.distribution = distribution.clone();
            meta.erasure.index = *slot;
            meta.mod_time = timestamp_at(1000);
            meta
        })
        .collect();
    let file_info = metas[0].clone();
    Trio { _drives: drives, disks, metas, file_info }
}

/// For every slot of `shuffled` the position of the drive in `original` it holds.
fn positions(original: &[Option<Arc<dyn StorageAPI>>], shuffled: &[Option<Arc<dyn StorageAPI>>]) -> Vec<Option<usize>> {
    shuffled
        .iter()
        .map(|slot| slot.as_ref().map(|disk| original.iter().position(|candidate| candidate.as_ref().is_some_and(|candidate| Arc::ptr_eq(candidate, disk))).unwrap()))
        .collect()
}

#[test]
fn consistent_copies_are_placed_by_their_own_erasure_index() {
    let trio = trio("shuffle-index");
    let (disks, metas) = shuffle_disks_and_parts_metadata_by_index(&trio.disks, &trio.metas, &trio.file_info);
    assert_eq!(positions(&trio.disks, &disks), vec![Some(1), Some(2), Some(0)]);
    assert_eq!(metas.iter().map(|meta| meta.erasure.index).collect::<Vec<_>>(), vec![1, 2, 3]);
}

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

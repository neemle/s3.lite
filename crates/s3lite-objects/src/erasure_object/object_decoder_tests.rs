//! The decoder of one version: it refuses a layout it cannot code, answers a read of no bytes
//! without touching a drive, and queues a repair only for the damage a repair can actually fix.

use crate::erasure_object::object_decoder::ObjectDecoder;
use crate::object_version_revision_tests::object_info;
use crate::restore_generation_tests::{drive, erasure_set};
use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::object::ObjectRef;

// A drive that holds nothing of the version: every read of it answers FileNotFound.
fn silent_drive() -> Option<Arc<dyn StorageAPI>> {
    Some(Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))) as Arc<dyn StorageAPI>)
}

// The copy of the version that the drive of distribution slot `slot` holds.
fn copy_at(version: &FileInfo, slot: usize) -> FileInfo {
    let mut copy = version.clone();
    copy.erasure.index = slot;
    copy
}

#[tokio::test]
async fn a_version_whose_metadata_names_a_zero_block_size_is_refused_before_any_shard_is_read() {
    let set = erasure_set((0..4).map(|_| silent_drive()).collect());
    let mut version = object_info();
    version.erasure.block_size = 0;

    let decoder = ObjectDecoder::new(
        &set,
        ObjectRef::new("reports", "report.csv"),
        ObjectSnapshot { file_info: &version, meta_arr: Vec::new(), online_disks: Vec::new() },
    );

    let Err(error) = decoder else {
        panic!("a coder with no block size would divide by zero, so it is never built");
    };
    assert!(
        s3lite_errkit::has(&error, &RequestError::InvalidArgument),
        "a coder with no block size would divide by zero, so the read stops before a drive is asked: {error:#}"
    );
}

#[tokio::test]
async fn a_copy_whose_metadata_is_not_a_coded_version_or_disagrees_about_the_layout_serves_no_shard() {
    let version = object_info();
    let mut other_layout = copy_at(&version, 2);
    other_layout.erasure.block_size = version.erasure.block_size + 1;
    let meta_arr = vec![FileInfo::default(), other_layout, copy_at(&version, 3), copy_at(&version, 4)];
    let set = erasure_set((0..4).map(|_| silent_drive()).collect());

    let decoder = ObjectDecoder::new(
        &set,
        ObjectRef::new("reports", "report.csv"),
        ObjectSnapshot { file_info: &version, meta_arr, online_disks: (0..4).map(|_| silent_drive()).collect() },
    )
    .expect("the version itself is coded; only two of its four copies are unusable");
    let mut written = Vec::new();

    let Err(error) = decoder.decode((0, 0), 0, version.size, &mut written).await else {
        panic!("two parity copies of a two-plus-two version cannot rebuild the part");
    };
    assert!(written.is_empty(), "a drive whose copy is not a coded version contributes nothing");
    assert!(
        s3lite_errkit::has(&error, &ErasureError::ReadQuorum),
        "the read says the shard quorum is missing: {error:#}"
    );
}

#[tokio::test]
async fn a_read_of_no_bytes_is_answered_without_reading_a_single_shard() {
    let version = object_info();
    let meta_arr = (1..=4).map(|slot| copy_at(&version, slot)).collect();
    let set = erasure_set((0..4).map(|_| silent_drive()).collect());

    let decoder = ObjectDecoder::new(
        &set,
        ObjectRef::new("reports", "report.csv"),
        ObjectSnapshot { file_info: &version, meta_arr, online_disks: (0..4).map(|_| silent_drive()).collect() },
    )
    .expect("the version is coded with two data and two parity blocks");
    let mut written = Vec::new();

    decoder
        .decode((0, 0), 0, 0, &mut written)
        .await
        .expect("a window of no bytes is already satisfied");

    assert!(written.is_empty(), "nothing is written for a read that asked for nothing");
}

// What the shard files hold of a part is laid out before any shard is read: a part length no shard file can have stops
// the read there.
#[tokio::test]
async fn a_part_of_a_length_no_shard_file_can_have_is_not_read() {
    let mut version = object_info();
    version.parts = vec![ObjectPartInfo { number: 1, size: -2, actual_size: -2, ..Default::default() }];
    let meta_arr = (1..=4).map(|slot| copy_at(&version, slot)).collect();
    let set = erasure_set((0..4).map(|_| silent_drive()).collect());
    let decoder = ObjectDecoder::new(
        &set,
        ObjectRef::new("reports", "report.csv"),
        ObjectSnapshot { file_info: &version, meta_arr, online_disks: (0..4).map(|_| silent_drive()).collect() },
    )
    .unwrap();
    let mut written = Vec::new();

    assert!(decoder.decode((0, 0), 0, 1, &mut written).await.is_err());
    assert!(written.is_empty());
}

// A version that has never been written has no ModTime, so the shuffle keeps the empty slot of a drive that holds
// nothing of it next to its live disk: the reader of that slot is refused by the validity of its metadata, not by
// the layout it names.
#[tokio::test]
async fn a_drive_that_holds_nothing_of_a_version_that_was_just_written_serves_no_shard() {
    let version = object_info();
    let mut just_written = version.clone();
    just_written.mod_time = Default::default();
    let meta_arr = vec![FileInfo::default(), FileInfo::default(), copy_at(&version, 3), copy_at(&version, 4)];
    let set = erasure_set((0..4).map(|_| silent_drive()).collect());

    let decoder = ObjectDecoder::new(
        &set,
        ObjectRef::new("reports", "report.csv"),
        ObjectSnapshot { file_info: &just_written, meta_arr, online_disks: (0..4).map(|_| silent_drive()).collect() },
    )
    .expect("the version is coded; only the layout of its copies is asked for");
    let mut written = Vec::new();

    let Err(error) = decoder.decode((0, 0), 0, version.size, &mut written).await else {
        panic!("two copies of a two-plus-two version cannot rebuild the part");
    };
    assert!(written.is_empty(), "a drive whose slot holds no metadata of the version contributes nothing");
    assert!(
        s3lite_errkit::has(&error, &ErasureError::ReadQuorum),
        "the read says the shard quorum is missing: {error:#}"
    );
}

#[tokio::test]
async fn only_damage_a_repair_can_fix_is_queued_for_a_partial_heal() {
    let set = erasure_set((0..2).map(|_| silent_drive()).collect());
    let version = object_info();
    let decoder = ObjectDecoder::new(
        &set,
        ObjectRef::new("reports", "report.csv"),
        ObjectSnapshot { file_info: &version, meta_arr: Vec::new(), online_disks: Vec::new() },
    )
    .expect("the version is coded");

    assert!(
        decoder.queue_heal(&anyhow::Error::new(StorageError::FileCorrupt)),
        "a corrupt shard is exactly what a partial heal rebuilds"
    );
    assert!(
        decoder.queue_heal(&anyhow::Error::new(StorageError::FileNotFound)),
        "a shard a drive no longer holds is rebuilt from the remaining copies"
    );
    assert!(
        !decoder.queue_heal(&anyhow::Error::new(StorageError::DiskAccessDenied)),
        "a drive that refused the read holds nothing to rebuild, so no heal is queued"
    );
}

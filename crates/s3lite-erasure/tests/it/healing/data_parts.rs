use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use s3lite_admin_types::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN, HealScanMode};
use s3lite_erasure::cmd::{
    EncodeSink, MetaTarget, PartsAudit, TIME_SENTINEL, VersionSource, check_object_with_all_parts,
    close_bitrot_writers, count_part_not_success, filter_online_disks_inplace, list_online_disks,
    new_bitrot_writer, new_erasure, read_all_file_info, write_all_metadata,
};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND, FileInfo,
};
use std::collections::HashMap;
use std::sync::Arc;
use crate::healing::constants::SIZE;
use crate::healing::parts_are::{all, audit, inputs, statuses, stored};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delete_markers_and_tiered_versions_have_no_data_to_check() {
    let stored = stored("audit-nodata", SIZE).await;
    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.transition_status = "complete".to_string();
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_DEEP_SCAN).await;
    assert_eq!(statuses(&audited), all(CHECK_PART_UNKNOWN), "tiered: the data is on the remote tier, nothing was checked");

    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.deleted = true;
        meta.parts = Vec::new();
        meta.size = 0;
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_DEEP_SCAN).await;
    assert!(audited.by_part.is_empty());
    assert!(audited.by_disk.values().all(Vec::is_empty), "a delete marker has no parts");
    assert_eq!(audited.online.iter().filter(|disk| disk.is_some()).count(), 6);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn inline_data_is_verified_in_the_metadata_itself() {
    let stored = stored("audit-inline", SIZE).await;
    let mut input = inputs(&stored).await;
    for (index, meta) in input.metas.iter_mut().enumerate() {
        meta.data = Some(std::fs::read(stored.part_path(index)).unwrap());
    }
    input.metas[4].data.as_mut().unwrap()[33] ^= 0x80;
    // the drives hold nothing for the audit to look at
    for index in 0..6 {
        std::fs::remove_file(stored.part_path(index)).unwrap();
    }
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[4] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&audited), want);

    // an object of zero bytes keeps its part entry and no data
    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.size = 0;
        meta.parts[0].size = 0;
        meta.data = None;
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    assert_eq!(statuses(&audited), all(CHECK_PART_SUCCESS));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_refuses_to_check_the_parts_fails_all_of_them() {
    let stored = stored("audit-refused", SIZE).await;
    let mut input = inputs(&stored).await;
    input.metas[3].parts[0].size = -1; // the drive refuses a negative part size
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    let mut want = all(CHECK_PART_SUCCESS);
    want[3] = CHECK_PART_FILE_CORRUPT;
    assert_eq!(statuses(&audited), want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_of_zero_bytes_without_parts_has_nothing_to_check() {
    let stored = stored("audit-empty", SIZE).await;
    let mut input = inputs(&stored).await;
    for meta in &mut input.metas {
        meta.size = 0;
        meta.parts = Vec::new();
    }
    input.latest = input.metas[0].clone();
    let audited = audit(input, HEAL_NORMAL_SCAN).await;
    assert!(audited.by_disk.values().all(Vec::is_empty) && audited.by_part.is_empty());
}

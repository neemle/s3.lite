use super::{
    PartsAudit, TIME_SENTINEL, check_object_with_all_parts, count_part_not_success, filter_online_disks_inplace,
    list_online_disks,
};
use crate::admin_types::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN};
use crate::cmd::new_streaming_bitrot_writer_buffer;
use crate::drive_tests::MemoryDrive;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, FileInfo,
    ObjectPartInfo, StorageError,
};
use std::sync::{Arc, Mutex};

fn info(slot: usize, second: i64) -> FileInfo {
    let mut object = FileInfo {
        data_dir: "data-directory".to_owned(),
        size: 6,
        mod_time: Timestamp(chrono::DateTime::from_timestamp(second, 0).unwrap()),
        parts: vec![ObjectPartInfo {
            number: 1,
            size: 6,
            ..Default::default()
        }],
        ..Default::default()
    };
    object.erasure.block_size = 6;
    object.erasure.data_blocks = 2;
    object.erasure.parity_blocks = 2;
    object.erasure.distribution = vec![1, 2, 3, 4];
    object.erasure.index = slot + 1;
    object
}

fn drive(normal: Option<Vec<i32>>, deep: Option<Vec<i32>>) -> Option<Arc<dyn StorageAPI>> {
    let mut drive = MemoryDrive::default();
    drive.parts = normal;
    drive.verified_parts = deep;
    Some(Arc::new(drive))
}

fn present(disks: &[Option<Arc<dyn StorageAPI>>]) -> Vec<bool> {
    disks.iter().map(Option::is_some).collect()
}

#[test]
fn online_selection_uses_the_common_modification_time_and_reports_legacy_mismatches() {
    let disks = std::array::from_fn::<_, 4, _>(|_| drive(None, None));
    let mut metadata = [info(0, 4), info(1, 4), info(2, 3), FileInfo::default()];
    metadata[1].xlv1 = true;
    let errors = [None, None, None, Some(StorageError::DiskNotFound.into())];
    let (mut selected, time, etag) = list_online_disks(&disks, &metadata, &errors, 2);
    assert_eq!(present(&selected), [true, true, false, false]);
    assert_eq!(time, metadata[0].mod_time);
    assert!(etag.is_empty());

    filter_online_disks_inplace(&metadata[0], &metadata, &mut selected);
    assert_eq!(present(&selected), [true, false, false, false]);
}

#[test]
fn replicated_metadata_with_different_times_can_agree_on_an_etag() {
    let disks = std::array::from_fn::<_, 4, _>(|_| drive(None, None));
    let mut metadata = [info(0, 1), info(1, 2), info(2, 3), FileInfo::default()];
    for file in &mut metadata[..2] {
        file.metadata.insert("etag".into(), "replicated-object".into());
    }
    metadata[2].version_id = "2b4b285a-6fa8-4fa7-aa41-b47589f8654c".into();
    let errors = [None, None, None, Some(StorageError::FileNotFound.into())];
    let (selected, time, etag) = list_online_disks(&disks, &metadata, &errors, 2);
    assert_eq!(time, *TIME_SENTINEL);
    assert_eq!(etag, "replicated-object");
    assert_eq!(present(&selected), [true, true, false, false]);

    let (selected, time, etag) = list_online_disks(&disks, &metadata, &errors, 3);
    assert_eq!(time, *TIME_SENTINEL);
    assert!(etag.is_empty());
    assert_eq!(present(&selected), [false; 4]);
}

#[test]
fn an_invalid_metadata_copy_does_not_make_its_disk_online() {
    let disks = std::array::from_fn::<_, 4, _>(|_| drive(None, None));
    let mut metadata = [info(0, 8), info(1, 8), info(2, 8), info(3, 7)];
    metadata[2].erasure.index = 0;
    let (selected, time, _) = list_online_disks(&disks, &metadata, &[None, None, None, None], 2);
    assert_eq!(time, metadata[0].mod_time);
    assert_eq!(present(&selected), [true, true, false, false]);
}

#[tokio::test]
async fn parts_audit_reports_stale_metadata_and_missing_drives_before_checking_parts() {
    let ctx = Ctx::background();
    let latest = info(0, 8);
    let mut metadata = vec![latest.clone(), info(1, 7), info(2, 8), info(3, 8)];
    let mut disks = vec![
        drive(Some(vec![CHECK_PART_SUCCESS]), None),
        drive(None, None),
        None,
        None,
    ];
    let errors = [None, None, None, Some(StorageError::FileNotFound.into())];
    let audit = PartsAudit {
        latest_meta: &latest,
        filter_by_e_tag: false,
        bucket: "bucket",
        object: "object",
        scan_mode: HEAL_NORMAL_SCAN,
    };

    let (by_disk, by_part) = check_object_with_all_parts(&ctx, &mut disks, &mut metadata, &errors, &audit).await;
    assert_eq!(
        by_part[&0],
        [
            CHECK_PART_SUCCESS,
            CHECK_PART_FILE_CORRUPT,
            CHECK_PART_DISK_NOT_FOUND,
            CHECK_PART_FILE_NOT_FOUND
        ],
    );
    assert_eq!(count_part_not_success(&by_part[&0]), 3);
    for (slot, &status) in by_part[&0].iter().enumerate() {
        assert_eq!(by_disk[&slot], [status]);
    }
    assert!(!metadata[1].is_valid());
    assert_eq!(present(&disks), [true, false, false, false]);
}

#[tokio::test]
async fn deep_audit_verifies_files_and_checks_inline_shards_locally() {
    let ctx = Ctx::background();
    let inline = Arc::new(Mutex::new(Vec::new()));
    let mut writer = new_streaming_bitrot_writer_buffer(inline.clone(), 3);
    writer.write(b"abc").await.unwrap();
    writer.close().await.unwrap();
    let inline = inline.lock().unwrap().clone();
    let latest = info(0, 8);
    let mut metadata = vec![latest.clone(), info(1, 8), info(2, 8), info(3, 8)];
    metadata[0].data = Some(inline.into());
    metadata[1].parts.clear();
    let mut disks = vec![
        drive(None, None),
        drive(None, None),
        drive(Some(vec![CHECK_PART_SUCCESS]), Some(vec![CHECK_PART_FILE_CORRUPT])),
        drive(None, None),
    ];
    let audit = PartsAudit {
        latest_meta: &latest,
        filter_by_e_tag: true,
        bucket: "bucket",
        object: "object",
        scan_mode: HEAL_DEEP_SCAN,
    };

    let (_, by_part) =
        check_object_with_all_parts(&ctx, &mut disks, &mut metadata, &[None, None, None, None], &audit).await;
    assert_eq!(
        by_part[&0],
        [
            CHECK_PART_SUCCESS,
            CHECK_PART_FILE_CORRUPT,
            CHECK_PART_FILE_CORRUPT,
            CHECK_PART_DISK_NOT_FOUND
        ],
    );
    assert_eq!(present(&disks), [true, false, true, true]);
}

#[tokio::test]
async fn only_a_consistent_set_can_use_distribution_to_reject_metadata() {
    let ctx = Ctx::background();
    let latest = info(0, 8);
    let mut mismatches = vec![latest.clone(), info(1, 8), info(2, 8), info(3, 8)];
    mismatches[1].erasure.index = 0;
    mismatches[2].erasure.index = 1;
    mismatches[2].erasure.distribution = vec![1, 2];
    mismatches[2].erasure.data_blocks = 1;
    mismatches[2].erasure.parity_blocks = 1;
    mismatches[3].erasure.index = 2;
    let audit = PartsAudit {
        latest_meta: &latest,
        filter_by_e_tag: false,
        bucket: "bucket",
        object: "object",
        scan_mode: HEAL_NORMAL_SCAN,
    };
    let mut disks = vec![drive(Some(vec![CHECK_PART_SUCCESS]), None); 4];
    let mut consistent = mismatches.clone();
    let (_, parts) =
        check_object_with_all_parts(&ctx, &mut disks, &mut consistent, &[None, None, None, None], &audit).await;
    assert_eq!(
        parts[&0],
        [
            CHECK_PART_SUCCESS,
            CHECK_PART_FILE_CORRUPT,
            CHECK_PART_FILE_CORRUPT,
            CHECK_PART_SUCCESS
        ]
    );
    assert_eq!(present(&disks), [true, false, false, true]);

    mismatches[0].erasure.index = 2;
    let mut disks = vec![drive(Some(vec![CHECK_PART_SUCCESS]), None); 4];
    let (_, parts) =
        check_object_with_all_parts(&ctx, &mut disks, &mut mismatches, &[None, None, None, None], &audit).await;
    assert_eq!(parts[&0], [CHECK_PART_SUCCESS; 4]);
    assert_eq!(present(&disks), [true; 4]);
}

#[tokio::test]
async fn a_delete_marker_and_a_remote_version_need_no_local_part_probe() {
    let ctx = Ctx::background();
    let mut deleted = FileInfo {
        deleted: true,
        ..info(0, 8)
    };
    deleted.parts.clear();
    let mut copies = vec![deleted.clone(); 4];
    let mut drives = vec![drive(None, None); 4];
    let audit = PartsAudit {
        latest_meta: &deleted,
        filter_by_e_tag: false,
        bucket: "bucket",
        object: "deleted",
        scan_mode: HEAL_NORMAL_SCAN,
    };
    let (by_disk, by_part) =
        check_object_with_all_parts(&ctx, &mut drives, &mut copies, &[None, None, None, None], &audit).await;
    assert!(by_part.is_empty());
    assert!(by_disk.values().all(Vec::is_empty));
    assert_eq!(present(&drives), [true; 4]);

    let mut remote = info(0, 8);
    remote.transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    let mut copies: Vec<_> = (0..4)
        .map(|i| {
            let mut copy = remote.clone();
            copy.erasure.index = i + 1;
            copy
        })
        .collect();
    let audit = PartsAudit {
        latest_meta: &remote,
        object: "tiered",
        ..audit
    };
    let (_, by_part) =
        check_object_with_all_parts(&ctx, &mut drives, &mut copies, &[None, None, None, None], &audit).await;
    assert_eq!(by_part[&0], [0; 4]);
    assert_eq!(present(&drives), [true; 4]);
}

#[tokio::test]
async fn auditing_an_empty_object_with_or_without_a_part_uses_the_recorded_layout() {
    let ctx = Ctx::background();
    let mut latest = info(0, 8);
    latest.size = 0;
    latest.parts[0].size = 0;
    let mut copies: Vec<_> = (0..4)
        .map(|slot| {
            let mut copy = latest.clone();
            copy.erasure.index = slot + 1;
            copy
        })
        .collect();
    let mut drives = vec![drive(None, None); 4];
    let audit = PartsAudit {
        latest_meta: &latest,
        filter_by_e_tag: false,
        bucket: "bucket",
        object: "empty",
        scan_mode: HEAL_NORMAL_SCAN,
    };
    let (_, by_part) =
        check_object_with_all_parts(&ctx, &mut drives, &mut copies, &[None, None, None, None], &audit).await;
    assert_eq!(by_part[&0], [CHECK_PART_SUCCESS; 4]);

    let mut legacy = latest.clone();
    legacy.parts.clear();
    copies.iter_mut().for_each(|copy| copy.parts.clear());
    let audit = PartsAudit {
        latest_meta: &legacy,
        ..audit
    };
    let (_, by_part) =
        check_object_with_all_parts(&ctx, &mut drives, &mut copies, &[None, None, None, None], &audit).await;
    assert!(by_part.is_empty());
    assert_eq!(present(&drives), [true; 4]);
}

use super::*;
use crate::drive_tests::MemoryDrive;
use s3lite_ctx::{Ctx, CtxError};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, storage_errors::StorageError};
use s3lite_types::domain::types::erasure_errors::ErasureError;
use std::sync::Arc;

fn versions(signature: u64, payload: u8) -> Vec<u8> {
    let mut record = signature.to_be_bytes().to_vec();
    record.push(payload);
    record
}

#[test]
fn version_quorum_compares_signatures_and_keeps_the_first_payload() {
    let first = versions(41, 1);
    let higher = versions(42, 2);
    let reports = [first.clone(), vec![0; 7], higher.clone(), versions(41, 3)];
    assert_eq!(reduce_common_versions(&reports, 2), first);
    assert!(reduce_common_versions(&reports, 3).is_empty());
    assert_eq!(reduce_common_versions(&reports[..3], 1), higher);
    assert!(reduce_common_versions(&[vec![0; 7]], 1).is_empty());
}

#[test]
fn data_directory_quorum_prefers_the_larger_name_on_a_tie() {
    let directories = ["v1", "v2", "v1", "v2", "v3"].map(str::to_owned);
    assert_eq!(reduce_common_data_dir(&directories, 2), "v2");
    assert!(reduce_common_data_dir(&directories, 3).is_empty());
}

#[test]
fn error_votes_skip_offline_disks_and_prefer_success_on_a_tie() {
    let ignored = [&StorageError::DiskNotFound as &dyn s3lite_errkit::ErrMatch];
    let mut reports = [
        Some(StorageError::FileNotFound.into()),
        Some(StorageError::DiskNotFound.into()),
        None,
        Some(StorageError::FileNotFound.into()),
        None,
    ];
    let (count, result) = reduce_errs(&mut reports, &ignored);
    assert_eq!(count, 2);
    assert!(result.is_none());

    let (count, result) = reduce_errs(&mut reports[..4], &ignored);
    assert_eq!(count, 2);
    assert_eq!(result.unwrap().to_string(), StorageError::FileNotFound.to_string());
    assert_eq!(
        reports[0].as_ref().unwrap().to_string(),
        StorageError::FileNotFound.to_string()
    );
}

#[test]
fn wrapped_cancellations_share_one_error_vote() {
    let direct = anyhow::Error::new(CtxError::Canceled);
    let wrapped = anyhow::Error::new(CtxError::Canceled).context("metadata read interrupted");
    let (count, error) = reduce_errs(&mut [Some(direct), Some(wrapped), None], &[]);
    assert_eq!(count, 2);
    assert_eq!(error.unwrap().to_string(), CtxError::Canceled.to_string());
}

#[test]
fn quorum_errors_distinguish_read_write_and_request_cancellation() {
    let ctx = Ctx::background().child();
    let mut reports = [None, Some(StorageError::DiskNotFound.into())];
    let ignored = [&StorageError::DiskNotFound as &dyn s3lite_errkit::ErrMatch];
    assert!(reduce_read_quorum_errs(&ctx, &mut reports, &ignored, 1).is_none());
    let read_error = reduce_read_quorum_errs(&ctx, &mut reports, &ignored, 2).unwrap();
    assert!(matches!(
        read_error.downcast_ref::<ErasureError>(),
        Some(ErasureError::ReadQuorum)
    ));
    let write_error = reduce_write_quorum_errs(&ctx, &mut reports, &ignored, 2).unwrap();
    assert!(matches!(
        write_error.downcast_ref::<ErasureError>(),
        Some(ErasureError::WriteQuorum)
    ));

    ctx.cancel();
    let canceled = reduce_read_quorum_errs(&ctx, &mut reports, &ignored, 1).unwrap();
    assert!(s3lite_ctx::is_canceled(&canceled));
}

#[tokio::test]
async fn offline_disks_keep_their_metadata_slots_and_report_missing_drives() {
    let source = VersionSource {
        origbucket: "",
        bucket: "bucket",
        object: "object",
        version_id: "",
        read_data: true,
        healing: false,
    };
    let disks = [None, None];
    let (metadata, errors) = read_all_file_info(&Ctx::background(), &disks, &source).await;
    assert_eq!(disk_count(&disks), 0);
    assert_eq!(metadata.len(), 2);
    assert!(metadata.iter().all(|entry| !entry.is_valid()));
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|error| matches!(
        error.as_ref().and_then(|error| error.downcast_ref::<StorageError>()),
        Some(StorageError::DiskNotFound)
    )));
}

#[test]
fn shard_distribution_reorders_part_checks_and_metadata_by_one_based_index() {
    let metadata = [
        FileInfo {
            name: "first".to_owned(),
            ..FileInfo::default()
        },
        FileInfo {
            name: "second".to_owned(),
            ..FileInfo::default()
        },
    ];
    let reversed = shuffle_parts_metadata(&metadata, &[2, 1]);
    assert_eq!(reversed[0].name, "second");
    assert_eq!(reversed[1].name, "first");
    assert_eq!(shuffle_check_parts(&[3, 2, 1], &[3, 1, 2]), [2, 1, 3]);
    assert_eq!(shuffle_check_parts(&[3, 2, 1], &[]), [3, 2, 1]);
}

#[tokio::test]
async fn reads_a_present_version_and_keeps_slot_errors_for_missing_versions() {
    let mut first = MemoryDrive::default();
    first.version = Some(FileInfo {
        version_id: "present".into(),
        ..Default::default()
    });
    let disks: [Option<Arc<dyn StorageAPI>>; 2] = [Some(Arc::new(first)), Some(Arc::new(MemoryDrive::default()))];
    let source = VersionSource {
        origbucket: "original",
        bucket: "bucket",
        object: "object",
        version_id: "present",
        read_data: false,
        healing: true,
    };
    let (metadata, errors) = read_all_file_info(&Ctx::background(), &disks, &source).await;
    assert_eq!(disk_count(&disks), 2);
    assert_eq!(metadata[0].version_id, "present");
    assert!(metadata[1].version_id.is_empty());
    assert!(errors[0].is_none());
    assert!(s3lite_errkit::has(
        errors[1].as_ref().unwrap(),
        &StorageError::FileNotFound
    ));
}

#[test]
fn disk_and_metadata_shuffles_preserve_the_distribution_and_filter_stale_entries() {
    let slots = [3, 1, 4, 2];
    let metadata: Vec<_> = slots
        .iter()
        .enumerate()
        .map(|(slot, &index)| {
            let mut info = FileInfo {
                name: format!("drive-{slot}"),
                mod_time: Timestamp(chrono::DateTime::from_timestamp(3, 0).unwrap()),
                ..Default::default()
            };
            info.erasure.data_blocks = 2;
            info.erasure.parity_blocks = 2;
            info.erasure.distribution = slots.to_vec();
            info.erasure.index = index;
            info
        })
        .collect();
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = metadata
        .iter()
        .map(|info| {
            let mut disk = MemoryDrive::default();
            disk.name.clone_from(&info.name);
            Some(Arc::new(disk) as Arc<dyn StorageAPI>)
        })
        .collect();
    let names = |disks: &[Option<Arc<dyn StorageAPI>>]| -> Vec<_> {
        disks
            .iter()
            .map(|disk| disk.as_ref().map(|disk| disk.string()).unwrap_or_default())
            .collect()
    };

    assert_eq!(
        names(&shuffle_disks(&disks, &slots)),
        ["drive-1", "drive-3", "drive-0", "drive-2"]
    );
    let reference = &metadata[0];
    let (resolved, _) = shuffle_disks_and_parts_metadata_by_index(&disks, &metadata, reference);
    assert_eq!(names(&resolved), ["drive-1", "drive-3", "drive-0", "drive-2"]);

    let mut stale = metadata.clone();
    stale[0].erasure.index = 2;
    let (resolved, infos) = shuffle_disks_and_parts_metadata_by_index(&disks, &stale, reference);
    assert_eq!(names(&resolved), ["drive-1", "drive-3", "", "drive-2"]);
    assert_eq!(infos[3].name, "drive-2");

    stale[1].xlv1 = true;
    stale[2].erasure.index = 0;
    let (resolved, infos) = shuffle_disks_and_parts_metadata_by_index(&disks, &stale, reference);
    assert_eq!(names(&resolved), ["", "drive-3", "drive-0", ""]);
    assert_eq!(infos[2].erasure.index, 2);

    let mut offline = disks;
    offline[0] = None;
    let (resolved, _) = shuffle_disks_and_parts_metadata_by_index(&offline, &metadata, reference);
    assert_eq!(names(&resolved), ["drive-1", "drive-3", "", "drive-2"]);

    let before_commit = FileInfo {
        mod_time: Timestamp::default(),
        ..reference.clone()
    };
    let (resolved, _) = shuffle_disks_and_parts_metadata(&offline, &stale, &before_commit);
    assert_eq!(names(&resolved), ["drive-1", "drive-3", "", "drive-2"]);
}

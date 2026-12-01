use super::*;
use crate::cmd::{TIME_SENTINEL, common_e_tag, common_time};
use crate::drive_tests::MemoryDrive;
use chrono::DateTime;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::{
    FileInfo, InsufficientReadQuorum, ObjectPartInfo, RQ_INCONSISTENT_META, RQ_INSUFFICIENT_ONLINE_DRIVES,
};
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use std::sync::Arc;

fn object_metadata(data_blocks: usize, parity_blocks: usize, index: usize) -> FileInfo {
    let mut metadata = FileInfo {
        size: 512,
        mod_time: modified_at(1),
        parts: vec![ObjectPartInfo {
            number: 1,
            size: 512,
            ..Default::default()
        }],
        ..FileInfo::default()
    };
    metadata.erasure.data_blocks = data_blocks;
    metadata.erasure.parity_blocks = parity_blocks;
    metadata.erasure.distribution = (1..=data_blocks + parity_blocks).collect();
    metadata.erasure.index = index;
    metadata
}

fn modified_at(seconds: i64) -> Timestamp {
    Timestamp(DateTime::from_timestamp(seconds, 0).unwrap())
}

#[test]
fn modification_times_ignore_missing_entries_and_break_ties_with_the_latest_time() {
    let times = [
        modified_at(1),
        TIME_SENTINEL.clone(),
        modified_at(2),
        Timestamp::default(),
    ];
    assert_eq!(common_time(&times, 1), modified_at(2));
    assert_eq!(common_time(&times, 2), *TIME_SENTINEL);
}

#[test]
fn etag_votes_ignore_empty_entries_and_keep_the_first_tag_on_a_tie() {
    let etags = ["old", "new", "", "new", "old"].map(str::to_owned);
    assert_eq!(common_e_tag(&etags, 2), "old");
    assert!(common_e_tag(&etags, 3).is_empty());
}

#[test]
fn multipart_lookup_skips_unset_part_numbers() {
    let metadata = object_metadata(2, 2, 1);
    assert_eq!(object_part_index(&metadata.parts, 1), 0);
    assert_eq!(object_part_index(&metadata.parts, 9), -1);
    assert_eq!(object_part_index_nums(&[0, 4, 9], 9), 2);
    assert_eq!(object_part_index_nums(&[0, 4, 9], 0), -1);
}

#[test]
fn metadata_quorum_can_agree_across_data_directories_and_update_version_properties() {
    let ctx = Ctx::background();
    let mut first = object_metadata(2, 2, 1);
    first.data_dir = "first-directory".to_owned();
    let mut second = object_metadata(2, 2, 2);
    second.data_dir = "other-directory".to_owned();
    second.successor_mod_time = modified_at(2);
    second.num_versions = 2;
    let mut third = second.clone();
    third.erasure.index = 3;
    let mut fourth = object_metadata(2, 2, 4);
    fourth.parts[0].size = 128;
    let metadata = [first, second, third, fourth];

    let info = pick_valid_file_info(&ctx, &metadata, modified_at(1), "", 2).unwrap();
    assert_eq!(info.data_dir, "first-directory");
    assert_eq!(info.successor_mod_time, modified_at(2));
    assert_eq!(info.num_versions, 2);
    assert!(!info.is_latest);

    let info = pick_valid_file_info(&ctx, &metadata, modified_at(1), "", 3).unwrap();
    assert_eq!(info.successor_mod_time, metadata[0].successor_mod_time);
    assert_eq!(info.num_versions, metadata[0].num_versions);

    let error = pick_valid_file_info(&ctx, &metadata, modified_at(1), "", 4).unwrap_err();
    assert_eq!(
        error.downcast_ref::<InsufficientReadQuorum>().unwrap().type_,
        RQ_INCONSISTENT_META
    );
    let error = pick_valid_file_info(&ctx, &metadata, modified_at(1), "", 0).unwrap_err();
    assert_eq!(
        error.downcast_ref::<InsufficientReadQuorum>().unwrap().type_,
        RQ_INSUFFICIENT_ONLINE_DRIVES
    );
}

#[test]
fn etag_fallback_ignores_invalid_metadata_and_requires_a_matching_tag() {
    let ctx = Ctx::background();
    let mut first = object_metadata(2, 2, 1);
    first.metadata.insert("etag".to_owned(), "common".to_owned());
    let mut second = first.clone();
    second.erasure.index = 2;
    second.mod_time = modified_at(2);
    let mut invalid = first.clone();
    invalid.erasure.index = 0;
    let metadata = [first, second, invalid];
    let info = pick_valid_file_info(&ctx, &metadata, TIME_SENTINEL.clone(), "common", 2).unwrap();
    assert_eq!(info.mod_time, modified_at(1));
    for tag in ["", "another-version"] {
        assert!(pick_valid_file_info(&ctx, &metadata, TIME_SENTINEL.clone(), tag, 2).is_err());
    }
    assert!(pick_valid_file_info(&ctx, &metadata, TIME_SENTINEL.clone(), "common", 3).is_err());
}

#[test]
fn equal_data_and_parity_require_one_extra_drive_for_writes() {
    let ctx = Ctx::background();
    let mut metadata: [_; 4] = std::array::from_fn(|i| object_metadata(2, 2, i + 1));
    let mut errors = [None, None, None, Some(StorageError::DiskNotFound.into())];
    assert_eq!(
        object_quorum_from_meta(&ctx, &metadata, &mut errors, 2).unwrap(),
        (2, 3)
    );
    let error = object_quorum_from_meta(&ctx, &metadata, &mut errors, 0).unwrap_err();
    assert!(matches!(
        error.downcast_ref::<ErasureError>(),
        Some(ErasureError::ReadQuorum)
    ));
    errors[3] = None;
    assert_eq!(
        object_quorum_from_meta(&ctx, &metadata, &mut errors, 0).unwrap(),
        (4, 4)
    );

    metadata[0].erasure.index = 0;
    metadata[1].erasure.index = 0;
    metadata[2].erasure.index = 0;
    let error = object_quorum_from_meta(&ctx, &metadata, &mut errors, 2).unwrap_err();
    assert_eq!(
        error.downcast_ref::<InsufficientReadQuorum>().unwrap().type_,
        RQ_INSUFFICIENT_ONLINE_DRIVES
    );
}

#[tokio::test]
async fn failed_metadata_quorum_rolls_back_new_writes_but_retains_unique_updates() {
    let ctx = Ctx::background();
    let first = Arc::new(MemoryDrive::default());
    let third = Arc::new(MemoryDrive::default());
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![Some(first.clone()), None, Some(third.clone())];
    let files = [object_metadata(2, 1, 3), object_metadata(2, 1, 2), FileInfo::default()];
    let target = MetaTarget {
        origbucket: "bucket",
        bucket: "bucket",
        prefix: "object",
        quorum: 2,
    };
    let key = format!("object/{XL_STORAGE_FORMAT_FILE}");

    let (_, error) = write_all_metadata(&ctx, &disks, target, &files).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &ErasureError::WriteQuorum));
    let missing = first.read_all(&ctx, "bucket".into(), key.clone()).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &StorageError::FileNotFound));
    assert!(third.files.lock().unwrap().is_empty());

    let (writable, error) = write_unique_file_info(&ctx, &disks, target, &files).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &ErasureError::WriteQuorum));
    assert!(writable[0].is_some());
    assert!(writable[1..].iter().all(Option::is_none));
    let contents = first.read_all(&ctx, "bucket".into(), key.clone()).await.unwrap();
    let stored: FileInfo = serde_json::from_slice(&contents).unwrap();
    assert_eq!(stored.erasure.index, 1);
    assert_eq!(stored.parts[0].number, 1);

    let target = MetaTarget { quorum: 1, ..target };
    let (writable, error) = write_all_metadata(&ctx, &disks, target, &files).await;
    assert!(error.is_none());
    assert!(writable[0].is_some());
    assert!(first.read_all(&ctx, "bucket".into(), key).await.is_ok());
}

#[test]
fn reads_tiered_versions_from_a_majority_and_preserves_the_write_quorum_rule() {
    let ctx = Ctx::background();
    let mut metadata: Vec<_> = (1..=6).map(|i| object_metadata(4, 2, i)).collect();
    for entry in &mut metadata[..4] {
        entry.transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
        entry.transitioned_obj_name = "remote-object".into();
        entry.transition_tier = "archive".into();
    }
    let mut errors = [None, None, None, None, Some(StorageError::DiskNotFound.into()), None];
    assert_eq!(
        object_quorum_from_meta(&ctx, &metadata, &mut errors, 2).unwrap(),
        (4, 4)
    );
    let remote = pick_valid_file_info(&ctx, &metadata, modified_at(1), "", 4).unwrap();
    assert_eq!(remote.transitioned_obj_name, "remote-object");
    metadata[0].transitioned_obj_name = "other-object".into();
    assert!(pick_valid_file_info(&ctx, &metadata, modified_at(1), "", 4).is_err());

    metadata[4] = FileInfo {
        deleted: true,
        ..Default::default()
    };
    metadata[5].size = 0;
    errors[4] = None;
    assert_eq!(list_object_parities(&metadata, &errors), [2, 2, 2, 2, 3, 3]);
    assert_eq!(common_parity(&[0, 0, 0, -1]), 0);
    assert_eq!(common_parity(&[1, 2, 2, 2, -1]), 2);
}

#[test]
fn competing_layouts_with_equal_votes_keep_the_lower_parity() {
    // A stale metadata copy may describe a wider erasure set.
    let metadata: [_; 6] = std::array::from_fn(|slot| {
        let parity = [4, 3][slot % 2];
        object_metadata(parity, parity, slot + 1)
    });
    let mut errors = [None, None, None, None, None, None];
    let parities = list_object_parities(&metadata, &errors);
    assert_eq!(parities, [4, 3, 4, 3, 4, 3]);
    assert_eq!(common_parity(&parities), 3);
    let ctx = Ctx::background();
    assert_eq!(
        object_quorum_from_meta(&ctx, &metadata, &mut errors, 3).unwrap(),
        (3, 4)
    );
}

#[test]
fn compressed_and_encrypted_versions_agree_on_their_encoding_in_quorum() {
    let ctx = Ctx::background();
    let mut first = object_metadata(2, 2, 1);
    let key = format!("{}compression", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX);
    first.metadata.insert(key.clone(), "s2".into());
    first.metadata.insert(
        s3lite_crypto::internal::crypto::META_SEALED_KEY_SSEC.to_owned(),
        "key".into(),
    );
    let mut second = first.clone();
    second.erasure.index = 2;
    let mut third = second.clone();
    third.erasure.index = 3;
    third.metadata.insert(key.clone(), "old-compression".into());
    let mut versions = [first, second, third];
    let selected = pick_valid_file_info(&ctx, &versions, modified_at(1), "", 2).unwrap();
    assert_eq!(selected.metadata.get(&key).unwrap(), "s2");
    versions[1].metadata.remove(&key);
    assert!(pick_valid_file_info(&ctx, &versions, modified_at(1), "", 2).is_err());
}

#[test]
fn a_zero_length_version_or_delete_marker_can_be_selected_without_data_shards() {
    let ctx = Ctx::background();
    let mut empty = object_metadata(2, 1, 1);
    empty.size = 0;
    empty.parts[0].size = 0;
    assert_eq!(
        pick_valid_file_info(&ctx, &[empty.clone()], empty.mod_time.clone(), "", 1)
            .unwrap()
            .size,
        0
    );

    let marker = FileInfo {
        deleted: true,
        size: 0,
        mod_time: modified_at(2),
        ..Default::default()
    };
    assert!(
        pick_valid_file_info(&ctx, &[marker], modified_at(2), "", 1)
            .unwrap()
            .deleted
    );
}

//! The small vocabulary of the pool engine that the rest of the core names: the status of a pool and how it survives the
//! message format, the rebalance values, the identity of a decommissioned bucket, and the shared error and delay lists.
use super::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use s3lite_bucket_types::timestamps::time_zero;
use s3lite_types::cmd::{BASE_IGNORED_ERRS, StorageError};

/// A pool in the middle of a decommission that has already moved some bytes.
fn walking() -> PoolStatus {
    PoolStatus {
        id: 3,
        cmd_line: "s3lite server /data".to_string(),
        last_update: Timestamp::from_secs_nanos(1_700_000_000, 0),
        decommission: Some(PoolDecommissionInfo { current_size: 12, bytes_done: 4_000, ..Default::default() }),
    }
}

#[test]
fn a_pool_status_starts_at_the_zero_time_and_copies_its_absent_decommission() {
    let empty = PoolStatus::default();
    assert_eq!(empty.id, 0);
    assert!(empty.cmd_line.is_empty());
    assert_eq!(empty.last_update, time_zero(), "a status that never updated shows the zero time");
    assert!(empty.decommission.is_none());
    let copy = empty.duplicate();
    assert!(copy.decommission.is_none(), "a status with no decommission copies to one with no decommission");
}

#[test]
fn a_copy_of_a_pool_status_holds_the_same_walk_and_shares_nothing_with_it() {
    let original = walking();
    let mut copy = original.duplicate();
    copy.id = 9;
    copy.decommission.as_mut().unwrap().current_size = 0;
    assert_eq!(original.id, 3, "the copy writes over nothing");
    assert_eq!(original.decommission.as_ref().unwrap().current_size, 12);
    assert_eq!(copy.decommission.as_ref().unwrap().bytes_done, 4_000, "the copy carries the record itself");
}

#[test]
fn a_pool_status_is_marshaled_with_its_decommission_and_read_back_whole() {
    let bytes = walking().marshal_msg(Vec::new()).unwrap();
    let mut read = PoolStatus::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty(), "the four fields are the whole map");
    assert_eq!(read.id, 3);
    assert_eq!(read.cmd_line, "s3lite server /data");
    assert_eq!(read.last_update, Timestamp::from_secs_nanos(1_700_000_000, 0));
    assert_eq!(read.decommission.as_ref().unwrap().current_size, 12);
}

#[test]
fn a_pool_status_with_no_decommission_reads_back_with_no_decommission() {
    let bytes = PoolStatus { decommission: None, ..walking() }.marshal_msg(Vec::new()).unwrap();
    let mut read = PoolStatus { decommission: Some(PoolDecommissionInfo::default()), ..Default::default() };
    read.unmarshal_msg(&bytes).unwrap();
    assert!(read.decommission.is_none(), "the nil marker clears a record the reader already had");
}

#[test]
fn a_field_of_the_wrong_kind_is_reported_with_the_name_of_the_field() {
    let mut status = PoolStatus::default();
    let text = msgp::append_string(Vec::new(), "not-a-number");
    let error = status.decode_field_id(&text).unwrap_err().to_string();
    assert!(error.contains("at ID"), "{error}");

    let number = msgp::append_int(Vec::new(), 7);
    let error = status.decode_field_cmd_line(&number).unwrap_err().to_string();
    assert!(error.contains("at CmdLine"), "{error}");

    let error = status.decode_field_last_update(&text).unwrap_err().to_string();
    assert!(error.contains("at LastUpdate"), "{error}");

    let error = status.decode_field_decommission(&number).unwrap_err().to_string();
    assert!(error.contains("at Decommission"), "{error}");
}

#[test]
fn the_rebalance_status_and_the_save_options_are_one_byte_on_the_wire() {
    let bytes = RebalStatus(2).marshal_msg(Vec::new()).unwrap();
    let mut read = RebalStatus::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read, RebalStatus(2));

    let bytes = RebalSaveOpts(1).marshal_msg(Vec::new()).unwrap();
    let mut read = RebalSaveOpts::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read, RebalSaveOpts(1));
}

#[test]
fn a_rebalance_value_of_the_wrong_kind_is_reported_with_its_own_name() {
    let text = msgp::append_string(Vec::new(), "not-a-number");
    let mut status = RebalStatus::default();
    let error = status.unmarshal_msg(&text).unwrap_err().to_string();
    assert!(error.contains("at rebalStatus"), "{error}");

    let mut options = RebalSaveOpts::default();
    let error = options.unmarshal_msg(&text).unwrap_err().to_string();
    assert!(error.contains("at rebalSaveOpts"), "{error}");
}

#[test]
fn a_decommissioned_bucket_is_named_by_its_prefix_and_reads_as_one_name() {
    let bucket = DecomBucketInfo { name: "photos".to_string(), prefix: "2024/".to_string() };
    assert_eq!(bucket.string(), "photos/2024/");
    assert_eq!(bucket.to_string(), "photos/2024/", "the display of the bucket is its joined name");
    assert_eq!(DecomBucketInfo { name: "photos".to_string(), prefix: String::new() }.string(), "photos", "a bucket with no prefix is the bucket alone");
    assert_eq!(DecomBucketInfo::default().string(), ".", "two empty parts clean to the empty path");
}

#[test]
fn a_decommission_error_shows_the_text_it_carries() {
    assert_eq!(DecomError { err: "disk gone".to_string() }.to_string(), "disk gone");
}

#[test]
fn the_identity_of_a_tiered_object_needs_the_tier_it_was_put_in() {
    let object = TierRemoteTuple { tier: "cold".to_string(), object: "photos/2024/a".to_string(), version_id: "v1".to_string() };
    assert!(object.equal(&object.clone()));
    let other_tier = TierRemoteTuple { tier: "warmer".to_string(), ..object.clone() };
    assert!(!object.equal(&other_tier), "the same object under another tier name is another object");
    let other_version = TierRemoteTuple { version_id: "v2".to_string(), ..object.clone() };
    assert!(!object.equal(&other_version));
}

#[test]
fn the_errors_a_bucket_operation_may_ignore_are_the_base_ones_plus_the_unusable_disks() {
    assert_eq!(BUCKET_OP_IGNORED_ERRS.len(), BASE_IGNORED_ERRS.len() + 2, "the base list plus a disk that denies access and a disk that is not formatted");
    for error in BASE_IGNORED_ERRS {
        assert!(BUCKET_OP_IGNORED_ERRS.contains(&error), "{error}");
    }
    assert!(BUCKET_OP_IGNORED_ERRS.contains(&StorageError::DiskAccessDenied));
    assert!(BUCKET_OP_IGNORED_ERRS.contains(&StorageError::UnformattedDisk));
    assert!(!BUCKET_OP_IGNORED_ERRS.contains(&StorageError::VolumeNotFound));
}

#[test]
fn a_bucket_metadata_operation_additionally_ignores_a_missing_volume() {
    assert_eq!(BUCKET_METADATA_OP_IGNORED_ERRS.len(), BUCKET_OP_IGNORED_ERRS.len() + 1);
    assert!(BUCKET_METADATA_OP_IGNORED_ERRS.contains(&StorageError::VolumeNotFound));
    for error in BUCKET_OP_IGNORED_ERRS.iter() {
        assert!(BUCKET_METADATA_OP_IGNORED_ERRS.contains(error), "the metadata list is the bucket list with one more entry");
    }
}

#[test]
fn the_retries_of_a_restore_publication_get_longer_and_stop_at_two_minutes() {
    assert_eq!(*RESTORE_PUBLICATION_DELAYS, [100, 1_000, 5_000, 30_000, 120_000].map(std::time::Duration::from_millis));
}

#[test]
fn the_three_decommission_metrics_are_the_three_slots_of_the_counter_array() {
    assert_eq!(DECOM_METRIC_DECOMMISSION_BUCKET.0, 0);
    assert_eq!(DECOM_METRIC_DECOMMISSION_OBJECT.0, 1);
    assert_eq!(DECOM_METRIC_DECOMMISSION_REMOVE_OBJECT.0, 2);
    assert_eq!(BG_HEALING_UUID, "0000-0000-0000-0000", "the heal of the background has one uuid every node shares");
}
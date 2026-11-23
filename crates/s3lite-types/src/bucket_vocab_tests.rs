//! The bucket vocabulary: usage JSON, restore attempts, bucket options and the buffer pool.
use anyhow::anyhow;
use crate::cmd::bucket_options;
use crate::cmd::bucket_options::BucketOptions;
use crate::cmd::data_usage_utils::{BucketTargetUsageInfo, BucketUsageInfo, DataUsageInfo};
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::restore_attempt::{
    RESTORE_ATTEMPT_KEY, RESTORE_CLEANUP_TIMEOUT, RESTORE_RECOVERY_DELAYS,
    RESTORE_RESET_ATTEMPT_TIMEOUT, RESTORE_TAKEOVER_WAIT, RestoreError, RestoreResetError,
    new_restore_attempt, restore_version_id,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::codec_check_tests::codec;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_time::Timestamp;

#[test]
fn a_data_usage_info_leaves_out_the_capacity_it_does_not_know() {
    let empty = serde_json::to_value(DataUsageInfo::default()).unwrap();
    for key in ["capacity", "usedCapacity", "freeCapacity"] {
        assert!(empty.get(key).is_none(), "{key} is left out while it is zero");
    }
    assert!(empty["objectsReplicationInfo"].is_null(), "Go writes the empty map as null");
    assert!(empty["bucketsUsageInfo"].is_object());

    let known = DataUsageInfo { total_capacity: 10, total_used_capacity: 4, total_free_capacity: 6, ..Default::default() };
    let json = serde_json::to_value(&known).unwrap();
    assert_eq!((json["capacity"].as_u64(), json["usedCapacity"].as_u64(), json["freeCapacity"].as_u64()), (Some(10), Some(4), Some(6)));
}

#[test]
fn the_replication_targets_of_a_bucket_are_written_when_there_are_some() {
    let mut bucket = BucketUsageInfo::default();
    assert!(serde_json::to_value(&bucket).unwrap()["objectsReplicationInfo"].is_null());
    bucket.replication_info.insert("arn".into(), BucketTargetUsageInfo { replicated_size: 5, replicated_count: 1, ..Default::default() });
    let json = serde_json::to_value(&bucket).unwrap();
    assert_eq!(json["objectsReplicationInfo"]["arn"]["objectsReplicatedTotalSize"], 5);
    let back: BucketUsageInfo = serde_json::from_value(json).unwrap();
    assert_eq!(back.replication_info["arn"].replicated_count, 1);
}

fn stored(version: &str) -> ObjectInfo {
    let mut info = ObjectInfo {
        version_id: version.into(),
        e_tag: "etag".into(),
        size: 10,
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        restore_ongoing: true,
        ..Default::default()
    };
    info.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.to_string();
    info
}

#[test]
fn a_restore_attempt_targets_the_version_it_was_made_for() {
    let object = stored("");
    let attempt = new_restore_attempt(&object);
    assert_eq!(attempt.version_id, NULL_VERSION_ID, "the null version is spelled out");
    assert_eq!(attempt.id.len(), 36);
    assert_eq!(restore_version_id("v1"), "v1");
    assert!(attempt.targets(&object));

    let mut changed = object.clone();
    changed.delete_marker = true;
    assert!(!attempt.targets(&changed), "a delete marker is not restored");
    for change in [
        (|info: &mut ObjectInfo| info.version_id = "other".into()) as fn(&mut ObjectInfo),
        |info| info.e_tag = "other".into(),
        |info| info.size = 11,
        |info| info.mod_time = Timestamp::from_secs_nanos(1, 0),
        |info| info.transitioned_object.status = String::new(),
    ] {
        let mut replaced = object.clone();
        change(&mut replaced);
        assert!(!attempt.targets(&replaced), "a replacement under the same version is not the target");
    }
}

#[test]
fn a_restore_attempt_owns_the_version_it_marked_ongoing() {
    let mut object = stored("v1");
    let attempt = new_restore_attempt(&object);
    assert!(!attempt.owns(&object), "the marker names no attempt yet");
    object.user_defined.insert(RESTORE_ATTEMPT_KEY.into(), attempt.id.clone());
    assert!(attempt.owns(&object));
    object.user_defined.insert(RESTORE_ATTEMPT_KEY.into(), "another".into());
    assert!(!attempt.owns(&object));
    object.user_defined.insert(RESTORE_ATTEMPT_KEY.into(), attempt.id.clone());
    object.restore_ongoing = false;
    assert!(!attempt.owns(&object), "a finished restore is nobody's");
    object.restore_ongoing = true;
    object.e_tag = "replaced".into();
    assert!(!attempt.owns(&object), "a replaced version is not the one the attempt marked");
}

#[test]
fn the_restore_outcomes_have_their_messages() {
    assert_eq!(RestoreError::RestoreInProgress.to_string(), "restore already in progress");
    assert_eq!(RestoreError::RestoreSuperseded.to_string(), "restore attempt superseded");
    assert_eq!(RestoreError::RestoreUnchanged.to_string(), "restore status unchanged");
    assert_eq!(RestoreError::RestoreMoved.to_string(), "restored version moved to another pool");
    assert_eq!(RestoreError::RestoreNotConverged.to_string(), "restore publication did not converge");
}

#[test]
fn the_restore_reset_error_keeps_its_cause_and_the_recovery_is_paced() {
    let reset = RestoreResetError { error: anyhow::anyhow!("lock lost") };
    assert_eq!(reset.to_string(), "lock lost");
    assert_eq!(format!("{reset:?}").contains("lock lost"), true);

    let delays = &*RESTORE_RECOVERY_DELAYS;
    assert_eq!(delays.len(), 6);
    assert!(delays.windows(2).all(|pair| pair[0] < pair[1]), "every retry waits longer than the one before");
    assert!(RESTORE_RESET_ATTEMPT_TIMEOUT < RESTORE_TAKEOVER_WAIT && RESTORE_TAKEOVER_WAIT < RESTORE_CLEANUP_TIMEOUT);
}

codec!(bucket_options, BucketOptions, BucketOptions { deleted: true, cached: false, no_metadata: true });

#[test]
fn the_hour_of_replication_counters_has_one_slot_per_minute() {
    let mut bytes = s3lite_msgp::append_map_header(Vec::new(), 1);
    bytes = s3lite_msgp::append_string(bytes, "Totals");
    bytes = s3lite_msgp::append_array_header(bytes, 2);
    bytes = s3lite_msgp::append_nil(s3lite_msgp::append_nil(bytes));
    let error = crate::reloc::replication::ReplicationLastHour::default().unmarshal_msg(&bytes).unwrap_err();
    assert!(format!("{error:#}").contains("60"), "the wrong number of minutes is refused: {error:#}");
}

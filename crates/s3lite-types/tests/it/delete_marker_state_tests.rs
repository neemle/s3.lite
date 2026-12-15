//! What a new delete marker stores: its own metadata without the keys of the running operation, or, for a creation writer
//! that brings none, the typed replication state.

use crate::xl_meta_fixtures_tests::{MARKER_VERSION, key, marker};
use s3lite_bucket_rules::internal::bucket::replication::REPLICA;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, XL_META_VERSION, XlMetaV2, XlMetaV2Version};
use s3lite_types::reloc::erasure::{VERSION_PURGE_STATUS_KEY, X_SRV_DATA_MOV, X_SRV_HEALING};
use s3lite_types::reloc::replication::target_reset_header;
use std::collections::HashMap;

/// The internal metadata of the delete marker that storing `file_info` adds, read back from the stored version.
fn stored_state(file_info: FileInfo) -> HashMap<String, String> {
    let mut meta = XlMetaV2::default();
    meta.add_version(file_info).unwrap();
    let mut version = XlMetaV2Version::default();
    version.unmarshal_v(XL_META_VERSION, &meta.versions[0].meta).unwrap();
    let marker = version.delete_marker.expect("a delete marker");
    marker.meta_sys.iter().map(|(name, value)| (name.clone(), String::from_utf8_lossy(value).to_string())).collect()
}

/// A delete marker with no stored metadata and a typed replication state.
fn state_only_marker() -> FileInfo {
    let mut state_only = marker(MARKER_VERSION, 1_000);
    let state = &mut state_only.replication_state;
    state.replica_status = REPLICA.clone();
    state.replica_time_stamp = Timestamp::from_secs_nanos(8_000, 500_000_000);
    state.replication_status_internal = "arn=PENDING;".to_string();
    state.replication_time_stamp = Timestamp::from_secs_nanos(7_000, 0);
    state.version_purge_status_internal = "arn=PENDING;".to_string();
    state.reset_statuses_map = HashMap::from([("arn1".to_string(), "reset-1".to_string()), (target_reset_header("arn2"), "reset-2".to_string())]);
    state_only
}

#[test]
fn the_stored_metadata_of_a_marker_is_kept_but_for_the_keys_of_the_operation_itself() {
    let mut file_info = marker(MARKER_VERSION, 1_000);
    let entries = [
        (key("replication-status"), "PENDING"),
        ("custom".to_string(), "kept"),
        (X_SRV_HEALING.clone(), "true"),
        (X_SRV_DATA_MOV.clone(), "true"),
        (key("tier-free-versionID"), "id"),
        (key("tier-free-marker"), ""),
        (key("tier-skip-fvid"), ""),
        ("x-older-internal-tier-free-versionID".to_string(), "upstream spelling"),
    ];
    file_info.metadata = entries.into_iter().map(|(name, value)| (name, value.to_string())).collect();
    let stored = stored_state(file_info);
    let mut names: Vec<_> = stored.keys().cloned().collect();
    names.sort();
    assert_eq!(names, ["custom".to_string(), key("replication-status")]);
    assert_eq!(stored["custom"], "kept");
}

#[test]
fn a_marker_with_no_stored_metadata_takes_the_typed_replication_state() {
    let stored = stored_state(state_only_marker());
    let expected = [
        (key("replica-status"), "REPLICA"),
        (key("replica-timestamp"), "1970-01-01T02:13:20.500Z"),
        (key("replication-status"), "arn=PENDING;"),
        (key("replication-timestamp"), "1970-01-01T01:56:40Z"),
        (VERSION_PURGE_STATUS_KEY.to_string(), "arn=PENDING;"),
        (target_reset_header("arn1"), "reset-1"),
        (target_reset_header("arn2"), "reset-2"),
    ];
    let expected: HashMap<String, String> = expected.into_iter().map(|(name, value)| (name, value.to_string())).collect();
    assert_eq!(stored, expected, "a reset key without the prefix gets it");
}

#[test]
fn stamps_that_are_zero_are_not_invented() {
    let mut no_stamps = marker(MARKER_VERSION, 1_000);
    no_stamps.replication_state.replica_status = REPLICA.clone();
    no_stamps.replication_state.replication_status_internal = "arn=PENDING;".to_string();
    assert_eq!(stored_state(no_stamps).len(), 2);
}

#[test]
fn the_typed_state_is_not_used_for_a_marker_that_is_healed_moved_or_has_metadata() {
    let state_only = state_only_marker();
    let mut healed = state_only.clone();
    healed.set_healing();
    assert!(stored_state(healed).is_empty());
    let mut moved = state_only.clone();
    moved.set_data_mov();
    assert!(stored_state(moved).is_empty());
    let mut stored = state_only;
    stored.metadata.insert("custom".to_string(), "v".to_string());
    assert_eq!(stored_state(stored).len(), 1);
    assert!(stored_state(marker(MARKER_VERSION, 1_000)).is_empty(), "no state at all");
}

use crate::internal::http as xhttp;
use crate::cmd::VERSION_PURGE_STATUS_KEY;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object};
use crate::cmd::xl_storage_format_v2::{
    FileInfoRequest, LEGACY_TYPE, META_TIER_NAME, META_TIER_STATUS, OBJECT_TYPE, VersionType,
    XlMetaV2, XlMetaV2Version,
};
use crate::internal::bucket::replication;
use crate::reloc::erasure::{X_SRV_DATA_MOV, X_SRV_HEALING};
use crate::domain::types::RequestError;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, FREE_VERSION_ID, MARKER_VERSION, SECOND_DIR, SECOND_VERSION, ids,
    key, legacy_layout, legacy_object, marker, meta_of, object, request, stored_version,
    transitioned, version_bytes, with_free_version,
};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::xl_meta_edit_tests::constants::SECOND;

pub(super) fn is(error: &anyhow::Error, wanted: &StorageError) -> bool {
    s3lite_errkit::has(error, wanted)
}

pub(super) fn deletion(version: &str) -> FileInfo {
    FileInfo { version_id: version.into(), mod_time: Timestamp::from_secs_nanos(5_000, 0), ..Default::default() }
}

pub(super) fn delete_marker_request(version: &str) -> FileInfo {
    FileInfo { deleted: true, ..deletion(version) }
}

pub(super) fn with_purge(mut file_info: FileInfo, status: &replication::VersionPurgeStatusType) -> FileInfo {
    file_info.replication_state.version_purge_status_internal = status.0.clone();
    file_info
}

pub(super) fn meta_text(meta: &XlMetaV2, index: usize, name: &str) -> Option<String> {
    let version = stored_version(meta, index);
    let sys = match (&version.object_v2, &version.delete_marker) {
        (Some(object), _) => &object.meta_sys,
        (_, Some(marker)) => &marker.meta_sys,
        _ => unreachable!("a version holds an object or a marker"),
    };
    sys.get(name).map(|value| String::from_utf8_lossy(value).to_string())
}

#[test]
fn deleting_a_version_removes_it_and_names_the_data_directory_to_remove() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000)]);
    assert_eq!(meta.delete_version(deletion(FIRST_VERSION)).unwrap(), FIRST_DIR);
    assert_eq!(ids(&meta), [SECOND_VERSION]);

    let error = meta.delete_version(deletion(FIRST_VERSION)).unwrap_err();
    assert!(is(&error, &StorageError::FileVersionNotFound), "{error:#}");
    let error = meta.delete_version(deletion("not-a-uuid")).unwrap_err();
    assert!(is(&error, &StorageError::FileVersionNotFound), "{error:#}");
}

#[test]
fn a_data_directory_that_another_version_uses_stays() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, FIRST_DIR, 2_000)]);
    assert_eq!(meta.delete_version(deletion(FIRST_VERSION)).unwrap(), "", "the other version still uses it");
    assert_eq!(meta.delete_version(deletion(SECOND_VERSION)).unwrap(), FIRST_DIR);
}

#[test]
fn the_null_version_is_deleted_by_an_empty_or_null_id() {
    let mut meta = meta_of([object("", FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000)]);
    assert_eq!(meta.delete_version(deletion("null")).unwrap(), FIRST_DIR);
    assert_eq!(ids(&meta), [SECOND_VERSION]);
    let mut meta = meta_of([object("", FIRST_DIR, 1_000)]);
    assert_eq!(meta.delete_version(deletion("")).unwrap(), FIRST_DIR);
    assert!(meta.versions.is_empty());
}

#[test]
fn a_delete_adds_a_delete_marker_over_the_versions() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    assert_eq!(meta.delete_version(delete_marker_request(MARKER_VERSION)).unwrap(), "");
    assert_eq!(ids(&meta), [MARKER_VERSION, FIRST_VERSION]);
    assert!(meta.is_latest_delete_marker());

    // On an unversioned object the null version is replaced by a marker.
    let mut unversioned = meta_of([object("", FIRST_DIR, 1_000)]);
    assert_eq!(unversioned.delete_version(delete_marker_request("")).unwrap(), FIRST_DIR);
    assert_eq!(ids(&unversioned), [""], "only the marker is left");
    assert!(unversioned.is_latest_delete_marker());
}

#[test]
fn a_delete_marker_with_no_time_is_not_added() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let error = meta.delete_version(FileInfo { mod_time: Timestamp::default(), ..delete_marker_request(MARKER_VERSION) }).unwrap_err();
    assert_eq!(error.to_string(), "internal error: invalid version entry generated");
}

#[test]
fn deleting_a_delete_marker_removes_it() {
    let mut meta = meta_of([marker(MARKER_VERSION, 2_000), object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    assert_eq!(meta.delete_version(deletion(MARKER_VERSION)).unwrap(), "");
    assert_eq!(ids(&meta), [FIRST_VERSION]);
}

#[test]
fn deleting_a_delete_marker_that_awaits_replication_keeps_it_with_the_new_state() {
    let mut meta = meta_of([marker(MARKER_VERSION, 2_000)]);
    let mut change = FileInfo { mark_deleted: true, ..delete_marker_request(MARKER_VERSION) };
    change.replication_state.replication_status_internal = replication::PENDING.0.clone();
    change.replication_state.replication_time_stamp = Timestamp::from_secs_nanos(7_000, 0);
    assert_eq!(meta.delete_version(change).unwrap(), "");
    assert_eq!(ids(&meta), [MARKER_VERSION]);
    assert_eq!(meta_text(&meta, 0, &key("replication-status")).as_deref(), Some("PENDING"));
    assert_eq!(meta_text(&meta, 0, &key("replication-timestamp")).as_deref(), Some("1970-01-01T01:56:40Z"));
}

#[test]
fn the_replica_state_of_a_delete_marker_is_recorded_with_its_own_keys() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut change = delete_marker_request(MARKER_VERSION);
    change.replication_state.replica_status = replication::REPLICA.clone();
    change.replication_state.replica_time_stamp = Timestamp::from_secs_nanos(8_000, 0);
    change.replication_state.version_purge_status_internal = replication::VERSION_PURGE_PENDING.0.clone();
    change.replication_state.reset_statuses_map = HashMap::from([("arn".to_string(), "reset-id".to_string())]);
    meta.delete_version(change).unwrap();
    assert_eq!(meta_text(&meta, 0, &key("replica-status")).as_deref(), Some("REPLICA"));
    assert_eq!(meta_text(&meta, 0, &key("replica-timestamp")).as_deref(), Some("1970-01-01T02:13:20Z"));
    assert_eq!(meta_text(&meta, 0, VERSION_PURGE_STATUS_KEY).as_deref(), Some("PENDING"));
    assert_eq!(meta_text(&meta, 0, "arn").as_deref(), Some("reset-id"));
    assert_eq!(meta_text(&meta, 0, &key("replication-status")), None);
}

#[test]
fn a_marker_whose_purge_is_complete_leaves_with_it_unless_it_is_the_null_marker() {
    let complete = |version: &str| with_purge(delete_marker_request(version), &replication::VERSION_PURGE_COMPLETE);
    let mut meta = meta_of([marker(MARKER_VERSION, 2_000)]);
    meta.delete_version(complete(MARKER_VERSION)).unwrap();
    assert!(meta.versions.is_empty(), "a completed purge removes the marker");

    let mut null_marker = meta_of([FileInfo { version_id: String::new(), ..marker("", 2_000) }]);
    null_marker.delete_version(complete("")).unwrap();
    assert_eq!(ids(&null_marker), [""], "the null marker is written again");
}

#[test]
fn a_marker_that_replicated_elsewhere_is_removed_and_written_again() {
    let mut meta = meta_of([marker(MARKER_VERSION, 2_000)]);
    let mut change = FileInfo { mark_deleted: true, ..delete_marker_request(MARKER_VERSION) };
    change.replication_state.replication_status_internal = replication::COMPLETED.0.clone();
    meta.delete_version(change).unwrap();
    assert_eq!(ids(&meta), [MARKER_VERSION]);
    assert_eq!(meta.versions[0].header.mod_time, 5_000 * SECOND, "a fresh marker, not an update of the old one");
    assert_eq!(meta_text(&meta, 0, &key("replication-status")).as_deref(), Some("COMPLETED"));
}

#[test]
fn deleting_a_legacy_object_names_its_directory_and_may_leave_a_marker() {
    let legacy = XlMetaV1Object {
        version: "1.0.1".into(),
        format: "xl".into(),
        stat: StatInfo { size: 10, mod_time: Timestamp::from_secs_nanos(500, 0), ..Default::default() },
        erasure: ErasureInfo { algorithm: "ReedSolomon".into(), data_blocks: 2, parity_blocks: 2, block_size: 1 << 20, distribution: vec![1, 2, 3, 4], ..Default::default() },
        data_dir: "legacy".into(),
        ..Default::default()
    };
    let mut meta = XlMetaV2::default();
    meta.add_legacy(legacy.clone()).unwrap();
    assert_eq!(meta.delete_version(deletion("")).unwrap(), "legacy");
    assert!(meta.versions.is_empty());

    let mut meta = XlMetaV2::default();
    meta.add_legacy(legacy).unwrap();
    assert_eq!(meta.delete_version(delete_marker_request("")).unwrap(), "legacy");
    assert!(meta.is_latest_delete_marker());
    assert_eq!(meta.versions.len(), 1);
}

#[test]
fn a_pending_purge_marks_the_version_and_keeps_its_data() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut change = with_purge(deletion(FIRST_VERSION), &replication::VERSION_PURGE_PENDING);
    change.replication_state.reset_statuses_map = HashMap::from([("arn".to_string(), "reset-id".to_string())]);
    assert_eq!(meta.delete_version(change).unwrap(), FIRST_DIR);
    assert_eq!(ids(&meta), [FIRST_VERSION], "the version stays until the purge completes");
    assert_eq!(meta_text(&meta, 0, VERSION_PURGE_STATUS_KEY).as_deref(), Some("PENDING"));
    assert_eq!(meta_text(&meta, 0, "arn").as_deref(), Some("reset-id"));
    let listed = meta.to_file_info_for(&request(FIRST_VERSION)).unwrap();
    assert!(listed.deleted, "reported deleted while the purge is pending");
}

#[test]
fn the_state_of_a_delete_decides_whether_it_only_updates_the_version() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    // A completed purge removes the version.
    let complete = with_purge(deletion(FIRST_VERSION), &replication::VERSION_PURGE_COMPLETE);
    assert_eq!(meta.delete_version(complete).unwrap(), FIRST_DIR);
    assert!(meta.versions.is_empty());

    // A delete of a marker that is a replica removes it.
    let mut meta = meta_of([marker(MARKER_VERSION, 2_000)]);
    let mut replica = delete_marker_request(MARKER_VERSION);
    replica.replication_state.replica_status = replication::REPLICA.clone();
    meta.delete_version(replica).unwrap();
    assert!(meta.versions.is_empty());

    // A pending purge of a marker only updates it.
    let mut meta = meta_of([marker(MARKER_VERSION, 2_000)]);
    let mut change = with_purge(delete_marker_request(MARKER_VERSION), &replication::VERSION_PURGE_PENDING);
    change.replication_state.purge_targets = HashMap::new();
    meta.delete_version(change).unwrap();
    assert_eq!(meta_text(&meta, 0, VERSION_PURGE_STATUS_KEY).as_deref(), Some("PENDING"));
}

pub(super) fn tiered_meta() -> XlMetaV2 {
    meta_of([transitioned(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000)])
}

pub(super) fn tier_deletion(version: &str) -> FileInfo {
    let mut file_info = FileInfo {
        transition_tier: "COLD".into(),
        transitioned_obj_name: "remote-object".into(),
        transition_version_id: "remote-version".into(),
        ..deletion(version)
    };
    file_info.set_tier_free_version_id(FREE_VERSION_ID);
    file_info
}

#[test]
fn deleting_a_tiered_version_leaves_a_free_version_for_the_remote_content() {
    let mut meta = tiered_meta();
    assert_eq!(meta.delete_version(tier_deletion(FIRST_VERSION)).unwrap(), FIRST_DIR);
    assert_eq!(ids(&meta), [SECOND_VERSION, FREE_VERSION_ID]);
    let free = meta.versions.iter().find(|version| version.header.free_version()).unwrap();
    assert_eq!(free.header.version_id, version_bytes(FREE_VERSION_ID));
    let free_info = meta.to_file_info_for(&request(FREE_VERSION_ID)).unwrap();
    assert!(free_info.tier_free_version());
    assert_eq!((free_info.transition_tier.as_str(), free_info.transitioned_obj_name.as_str()), ("COLD", "remote-object"));
    assert_eq!(free_info.transition_version_id, "remote-version");
    assert_eq!(free_info.mod_time.unix_nanos(), 1_000 * SECOND, "the free version has the time of the object it tracks");
}

#[test]
fn a_version_that_skips_the_free_version_leaves_none() {
    let mut meta = tiered_meta();
    let mut change = tier_deletion(FIRST_VERSION);
    change.set_skip_tier_free_version();
    meta.delete_version(change).unwrap();
    assert_eq!(ids(&meta), [SECOND_VERSION]);
}

#[test]
fn an_object_that_is_not_tiered_leaves_no_free_version() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.delete_version(tier_deletion(FIRST_VERSION)).unwrap();
    assert!(meta.versions.is_empty());
}

#[test]
#[should_panic(expected = "Invalid Tier Object delete marker versionId")]
fn a_free_version_needs_a_valid_id() {
    let mut meta = tiered_meta();
    let mut change = tier_deletion(FIRST_VERSION);
    change.set_tier_free_version_id("not-a-uuid");
    let _ = meta.delete_version(change);
}

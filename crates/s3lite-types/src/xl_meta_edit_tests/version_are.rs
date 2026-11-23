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
use crate::xl_meta_edit_tests::marker_version::{delete_marker_request, deletion, is, meta_text, tier_deletion, with_purge};

#[test]
fn the_parts_and_the_metadata_of_a_version_are_stored_as_they_are_given() {
    let mut stored = object(FIRST_VERSION, FIRST_DIR, 1_000);
    stored.parts = vec![
        ObjectPartInfo { number: 1, size: 6, actual_size: 6, e_tag: "tag".into(), index: vec![1], ..Default::default() },
        ObjectPartInfo { number: 2, size: 4, actual_size: 4, ..Default::default() },
    ];
    stored.checksum = Some(vec![5, 6]);
    for (name, value) in [
        ("custom", "user"),
        (key("kept").as_str(), "internal"),
        (X_SRV_HEALING.as_str(), "true"),
        (X_SRV_DATA_MOV.as_str(), "true"),
    ] {
        stored.metadata.insert(name.to_string(), value.to_string());
    }
    stored.set_tier_free_version_id(FREE_VERSION_ID);
    stored.set_tier_free_version();
    let meta = meta_of([stored]);
    let read = meta.to_file_info_for(&request(FIRST_VERSION)).unwrap();
    assert_eq!((read.parts[0].e_tag.as_str(), read.parts[1].e_tag.as_str()), ("tag", ""));
    assert_eq!((read.parts[0].index.clone(), read.parts[1].index.clone()), (vec![1], Vec::new()));
    assert_eq!(read.checksum, Some(vec![5, 6]));
    assert_eq!(read.metadata["custom"], "user");
    assert_eq!(read.metadata[&key("kept")], "internal");
    for skipped in [X_SRV_HEALING.as_str(), X_SRV_DATA_MOV.as_str()] {
        assert!(!read.metadata.contains_key(skipped), "{skipped}");
    }
    assert!(!read.tier_free_version() && read.tier_free_version_id().is_empty(), "the free version bookkeeping is not stored");
}

#[test]
fn a_version_of_an_unknown_type_is_neither_deleted_nor_updated() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.versions[0].header.type_ = VersionType(9);
    assert!(is(&meta.delete_version(deletion(FIRST_VERSION)).unwrap_err(), &StorageError::FileVersionNotFound));
    let update = FileInfo { version_id: FIRST_VERSION.into(), ..Default::default() };
    assert!(is(&meta.update_object_version(update).unwrap_err(), &StorageError::FileVersionNotFound));
}

#[test]
fn a_delete_that_follows_a_pending_purge_removes_the_object_and_adds_the_marker() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let change = with_purge(delete_marker_request(FIRST_VERSION), &replication::VERSION_PURGE_PENDING);
    assert_eq!(meta.delete_version(change).unwrap(), FIRST_DIR);
    assert_eq!(ids(&meta), [FIRST_VERSION]);
    assert!(meta.is_latest_delete_marker(), "the object is replaced by a marker of the same id");
}

#[test]
fn a_tiered_version_is_found_behind_the_other_versions() {
    let mut meta = meta_of([transitioned(FIRST_VERSION, FIRST_DIR, 1_000), marker(MARKER_VERSION, 2_000)]);
    assert_eq!(meta.delete_version(tier_deletion(FIRST_VERSION)).unwrap(), FIRST_DIR);
    assert_eq!(ids(&meta), [MARKER_VERSION, FREE_VERSION_ID]);
}

#[test]
fn a_marker_that_carries_state_is_updated_and_a_completed_purge_removes_it() {
    let mut stored = marker(MARKER_VERSION, 2_000);
    stored.metadata.insert(key("replica-status"), "REPLICA".to_string());
    let mut meta = meta_of([stored]);
    let mut change = FileInfo { mark_deleted: true, ..delete_marker_request(MARKER_VERSION) };
    change.replication_state.reset_statuses_map = HashMap::from([("arn".to_string(), "reset-id".to_string())]);
    meta.delete_version(change).unwrap();
    assert_eq!(meta_text(&meta, 0, &key("replica-status")).as_deref(), Some("REPLICA"), "what was there stays");
    assert_eq!(meta_text(&meta, 0, "arn").as_deref(), Some("reset-id"));

    let mut completed = meta_of([marker(MARKER_VERSION, 2_000)]);
    let finished = FileInfo { mark_deleted: true, ..with_purge(delete_marker_request(MARKER_VERSION), &replication::VERSION_PURGE_COMPLETE) };
    completed.delete_version(finished).unwrap();
    assert!(completed.versions.is_empty());
}

#[test]
fn the_latest_free_version_is_the_one_a_last_resort_read_returns() {
    let mut meta = with_free_version();
    let second_free = "77777777-7777-4777-8777-777777777777";
    meta.add_version(transitioned(MARKER_VERSION, FIRST_DIR, 500)).unwrap();
    let mut change = FileInfo { version_id: MARKER_VERSION.into(), ..Default::default() };
    change.set_tier_free_version_id(second_free);
    meta.add_free_version(change).unwrap();
    meta.versions.retain(|version| version.header.free_version());
    assert_eq!(meta.versions.len(), 2);
    let wanting_free = FileInfoRequest { incl_free_vers: true, ..request("") };
    assert_eq!(meta.to_file_info_for(&wanting_free).unwrap().version_id, FREE_VERSION_ID, "the newest of them");
}

#[test]
fn a_version_of_an_unknown_type_adds_no_data_directory() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.versions[0].header.type_ = VersionType(9);
    assert!(meta.get_data_dirs().unwrap().is_empty());
}

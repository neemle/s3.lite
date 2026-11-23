//! The metadata of delete markers, the prefix of internal keys at the xl.meta boundary, the decrypter port and the pool of
//! metadata buffers.
use anyhow::anyhow;
use crate::cmd::meta_decrypter::{MetaDecrypter, NoDecrypter};
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::storage_datatypes::{FileInfo, FileInfoVersions};
use crate::cmd::xl_storage_delete_marker::delete_marker_metadata;
use crate::cmd::xl_storage_format_v1::XlMetaV1Object;
use crate::cmd::xl_storage_format_v2::{META_DATA_READ_DEFAULT, meta_data_pool_get, meta_data_pool_put};
use crate::cmd::xl_storage_meta_prefix::rekey_metadata;
use crate::reloc::erasure::VERSION_PURGE_STATUS_KEY;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::reloc::erasure::{TIER_FVID, TIER_FV_MARKER, TIER_SKIP_FVID, X_SRV_DATA_MOV, X_SRV_HEALING};
use crate::reloc::replication::target_reset_header;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::xl_meta_fixtures_tests::{FIRST_DIR, FIRST_VERSION, MARKER_VERSION, key, marker, object};
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn text(metadata: &HashMap<String, Vec<u8>>, name: &str) -> Option<String> {
    metadata.get(name).map(|value| String::from_utf8_lossy(value).to_string())
}

fn marker_with_metadata(entries: &[(String, &str)]) -> FileInfo {
    FileInfo { metadata: entries.iter().map(|(name, value)| (name.clone(), value.to_string())).collect(), ..marker(MARKER_VERSION, 1_000) }
}

#[test]
fn the_stored_metadata_of_a_marker_is_kept_but_for_the_keys_of_the_operation_itself() {
    let file_info = marker_with_metadata(&[
        (key("replication-status"), "PENDING"),
        ("custom".to_string(), "kept"),
        (X_SRV_HEALING.clone(), "true"),
        (X_SRV_DATA_MOV.clone(), "true"),
        (key(TIER_FVID), "id"),
        (key(TIER_FV_MARKER), ""),
        (key(TIER_SKIP_FVID), ""),
        (format!("x-minio-internal-{TIER_FVID}"), "upstream spelling"),
    ]);
    let metadata = delete_marker_metadata(file_info);
    let mut names: Vec<_> = metadata.keys().cloned().collect();
    names.sort();
    assert_eq!(names, ["custom".to_string(), key("replication-status")]);
    assert_eq!(text(&metadata, "custom").as_deref(), Some("kept"));
}

/// A delete marker with no stored metadata and a typed replication state.
fn state_only_marker() -> FileInfo {
    let mut state_only = marker(MARKER_VERSION, 1_000);
    state_only.replication_state.replica_status = crate::internal::bucket::replication::REPLICA.clone();
    state_only.replication_state.replica_time_stamp = Timestamp::from_secs_nanos(8_000, 500_000_000);
    state_only.replication_state.replication_status_internal = "arn=PENDING;".to_string();
    state_only.replication_state.replication_time_stamp = Timestamp::from_secs_nanos(7_000, 0);
    state_only.replication_state.version_purge_status_internal = "arn=PENDING;".to_string();
    state_only.replication_state.reset_statuses_map = HashMap::from([
        ("arn1".to_string(), "reset-1".to_string()),
        (target_reset_header("arn2"), "reset-2".to_string()),
    ]);
    state_only
}

#[test]
fn a_marker_with_no_stored_metadata_takes_the_typed_replication_state_unless_it_is_healed_or_moved() {
    let state_only = state_only_marker();
    let metadata = delete_marker_metadata(state_only.clone());
    assert_eq!(text(&metadata, &key("replica-status")).as_deref(), Some("REPLICA"));
    assert_eq!(text(&metadata, &key("replica-timestamp")).as_deref(), Some("1970-01-01T02:13:20.500Z"));
    assert_eq!(text(&metadata, &key("replication-status")).as_deref(), Some("arn=PENDING;"));
    assert_eq!(text(&metadata, &key("replication-timestamp")).as_deref(), Some("1970-01-01T01:56:40Z"));
    assert_eq!(text(&metadata, VERSION_PURGE_STATUS_KEY).as_deref(), Some("arn=PENDING;"));
    assert_eq!(text(&metadata, &target_reset_header("arn1")).as_deref(), Some("reset-1"), "a reset key without the prefix gets it");
    assert_eq!(text(&metadata, &target_reset_header("arn2")).as_deref(), Some("reset-2"));
    assert_eq!(metadata.len(), 7);

    // Stamps that are zero are not invented.
    let mut no_stamps = marker(MARKER_VERSION, 1_000);
    no_stamps.replication_state.replica_status = crate::internal::bucket::replication::REPLICA.clone();
    no_stamps.replication_state.replication_status_internal = "arn=PENDING;".to_string();
    let metadata = delete_marker_metadata(no_stamps);
    assert_eq!(metadata.len(), 2);
}

#[test]
fn a_marker_with_replication_state_that_is_healed_or_moved_or_has_metadata_uses_none_of_it() {
    let state_only = state_only_marker();
    // The same state on a marker that is healed, or moved, or has stored metadata, is not used.
    let mut healed = state_only.clone();
    healed.set_healing();
    assert!(delete_marker_metadata(healed).is_empty());
    let mut moved = state_only.clone();
    moved.set_data_mov();
    assert!(delete_marker_metadata(moved).is_empty());
    let mut stored = state_only;
    stored.metadata.insert("custom".to_string(), "v".to_string());
    assert_eq!(delete_marker_metadata(stored).len(), 1);
    assert!(delete_marker_metadata(marker(MARKER_VERSION, 1_000)).is_empty(), "no state at all");
}

#[test]
fn the_keys_of_a_map_are_rewritten_to_the_prefix_asked_for() {
    let mut metadata = HashMap::from([
        ("x-minio-internal-actual-size".to_string(), "1".to_string()),
        ("X-Minio-Internal-Compression".to_string(), "2".to_string()),
        (key("replication-status"), "3".to_string()),
        ("content-type".to_string(), "4".to_string()),
    ]);
    rekey_metadata(&mut metadata, MetaPrefix::S3lite);
    let mut names: Vec<_> = metadata.keys().cloned().collect();
    names.sort();
    assert_eq!(names, ["X-S3lite-Internal-Compression", "content-type", "x-s3lite-internal-actual-size", "x-s3lite-internal-replication-status"]);
    rekey_metadata(&mut metadata, MetaPrefix::Upstream);
    assert!(metadata.contains_key("x-minio-internal-actual-size") && metadata.contains_key("X-Minio-Internal-Compression"));
    assert_eq!(metadata["content-type"], "4");
    let before = metadata.clone();
    rekey_metadata(&mut metadata, MetaPrefix::Upstream);
    assert_eq!(metadata, before, "nothing changes when the prefix is the one asked for");
}

#[test]
fn a_file_info_travels_under_the_prefix_of_the_wire_and_comes_back_logical() {
    let mut file_info = object(FIRST_VERSION, FIRST_DIR, 1_000);
    file_info.metadata.insert(key("actual-size"), "10".to_string());
    let wire = file_info.clone().for_wire(MetaPrefix::Upstream);
    assert!(wire.metadata.contains_key("x-minio-internal-actual-size"));
    assert_eq!(wire.from_wire().metadata, file_info.metadata);

    let versions = FileInfoVersions { versions: vec![file_info.clone()], ..Default::default() };
    let on_wire = versions.for_wire(MetaPrefix::Upstream);
    assert!(on_wire.versions[0].metadata.contains_key("x-minio-internal-actual-size"));
    assert_eq!(on_wire.from_wire().versions[0].metadata, file_info.metadata);
}

#[test]
fn the_metadata_of_a_legacy_object_is_read_in_the_logical_prefix() {
    let legacy = XlMetaV1Object { meta: Some(HashMap::from([("x-minio-internal-actual-size".to_string(), "1".to_string())])), ..Default::default() };
    assert_eq!(legacy.logical_meta(), HashMap::from([(format!("{RESERVED_METADATA_PREFIX_LOWER}actual-size"), "1".to_string())]));
    assert!(XlMetaV1Object::default().logical_meta().is_empty());
}

struct Opens;

impl MetaDecrypter for Opens {
    fn decrypt_object_meta(&self, _object_info: &ObjectInfo, _ssec_key: &[u8], _base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Ok(input)
    }
}

#[test]
fn a_decrypter_opens_metadata_unless_it_says_it_cannot() {
    assert!(Opens.decrypts(), "the default decrypter can open");
    assert_eq!(Opens.decrypt_object_meta(&ObjectInfo::default(), &[], "key", vec![1, 2]).unwrap(), [1, 2]);
    assert!(!NoDecrypter.decrypts());
}

#[test]
fn the_pool_keeps_the_metadata_buffers_of_a_useful_size_only() {
    meta_data_pool_put(Vec::with_capacity(8));
    meta_data_pool_put(Vec::with_capacity(META_DATA_READ_DEFAULT * 8));
    meta_data_pool_put(Vec::with_capacity(META_DATA_READ_DEFAULT));
    for _ in 0..20 {
        let buffer = meta_data_pool_get();
        assert!(buffer.is_empty());
        assert!(buffer.capacity() >= META_DATA_READ_DEFAULT && buffer.capacity() < META_DATA_READ_DEFAULT * 4, "{}", buffer.capacity());
    }
}

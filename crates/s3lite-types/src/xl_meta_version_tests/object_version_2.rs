use crate::internal::http as xhttp;
use s3lite_msgp as msgp;
use crate::cmd::VERSION_PURGE_STATUS_KEY;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object, XlMetaV1ObjectSrv};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, HIGHWAY_HASH, INVALID_CHECKSUM_ALGO, INVALID_ERASURE_ALGO, LEGACY_TYPE,
    META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, OBJECT_TYPE,
    REED_SOLOMON, SIGNATURE_ERR, VersionType, XL_FLAG_INLINE_DATA, XlFlags, XlMetaV2DeleteMarker,
    XlMetaV2Object, XlMetaV2Version,
};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, SECOND_DIR, key, marker, meta_of, object,
    transitioned, version_bytes,
};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::xl_meta_version_tests::constants::SECOND;
use crate::xl_meta_version_tests::object_version::{legacy_object, legacy_version, marker_version, object_version, rich_object_version, stored_marker, stored_object, sys};

#[test]
fn an_object_version_becomes_the_file_info_of_the_object_layer() {
    let file_info = rich_object_version().to_file_info("bucket", "object", true).unwrap();
    assert_eq!((file_info.volume.as_str(), file_info.name.as_str()), ("bucket", "object"));
    assert_eq!((file_info.version_id.as_str(), file_info.data_dir.as_str()), (FIRST_VERSION, FIRST_DIR));
    assert_eq!((file_info.size, file_info.mod_time.unix_nanos(), file_info.written_by_version), (10, 1_000 * SECOND, 42));
    assert_eq!(file_info.parts.len(), 2);
    assert_eq!((file_info.parts[0].number, file_info.parts[0].size, file_info.parts[0].actual_size), (1, 6, 6));
    assert_eq!((file_info.parts[0].e_tag.as_str(), file_info.parts[1].e_tag.as_str()), ("etag-1", "etag-2"));
    assert_eq!((file_info.parts[0].index.clone(), file_info.parts[1].index.clone()), (vec![7], Vec::new()));
}

#[test]
fn the_erasure_layout_of_an_object_version_is_reported() {
    let file_info = rich_object_version().to_file_info("bucket", "object", true).unwrap();
    assert_eq!(file_info.erasure.algorithm, "ReedSolomon");
    assert_eq!((file_info.erasure.data_blocks, file_info.erasure.parity_blocks, file_info.erasure.index), (2, 2, 3));
    assert_eq!(file_info.erasure.distribution, vec![1, 2, 3, 4]);
    assert_eq!(file_info.erasure.block_size, 1 << 20);

    let without_parts = rich_object_version().to_file_info("bucket", "object", false).unwrap();
    assert!(without_parts.parts.is_empty());
}

#[test]
fn the_metadata_of_an_object_version_keeps_what_is_internal_and_drops_what_a_client_controls() {
    let file_info = rich_object_version().to_file_info("bucket", "object", true).unwrap();
    assert_eq!(file_info.metadata.get("content-type").map(String::as_str), Some("text/plain"));
    assert_eq!(file_info.metadata.get(&key("actual-size")).map(String::as_str), Some("10"));
    assert!(!file_info.metadata.contains_key(xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH), "attacker controlled keys are dropped");
    assert!(!file_info.metadata.contains_key(xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5));
    assert!(!file_info.metadata.contains_key("x-amz-storage-class"), "the default storage class is not reported");
    assert!(!file_info.tier_free_version() && file_info.tier_free_version_id().is_empty());
    assert!(!file_info.metadata.contains_key("not-internal"));
    assert_eq!(file_info.checksum, Some(vec![1, 2, 3]));
    assert!(!file_info.deleted);
}

#[test]
fn the_tags_and_indexes_of_the_parts_are_taken_only_when_every_part_has_one() {
    let stored = XlMetaV2Object { part_e_tags: msgp::Nilable::nil(), part_indices: msgp::Nilable::nil(), ..stored_object() };
    let file_info = object_version(stored).to_file_info("bucket", "object", true).unwrap();
    assert!(file_info.parts.iter().all(|part| part.e_tag.is_empty() && part.index.is_empty()));
}

#[test]
fn the_replication_and_purge_state_of_an_object_is_reported() {
    let mut stored = stored_object();
    stored.meta_sys.insert(key("replication-status"), b"COMPLETED".to_vec());
    stored.meta_sys.insert(VERSION_PURGE_STATUS_KEY.to_string(), b"arn1=PENDING;".to_vec());
    let file_info = object_version(stored).to_file_info("bucket", "object", false).unwrap();
    assert_eq!(file_info.metadata.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).map(String::as_str), Some("COMPLETED"));
    assert!(file_info.deleted, "a version with a pending purge is reported deleted");
    assert_eq!(file_info.metadata.get(VERSION_PURGE_STATUS_KEY).map(String::as_str), Some("arn1=PENDING;"));
}

#[test]
fn a_transitioned_object_reports_its_remote_copy() {
    let mut stored = stored_object();
    stored.meta_sys = sys(&[
        (META_TIER_STATUS.clone(), "complete"),
        (META_TIER_OBJ_NAME.clone(), "remote-object"),
        (META_TIER_VERSION_ID.clone(), "remote-version"),
        (META_TIER_NAME.clone(), "COLD"),
        (key("crc"), ""),
    ]);
    let file_info = object_version(stored).to_file_info("bucket", "object", false).unwrap();
    assert_eq!(file_info.transition_status, "complete");
    assert_eq!(file_info.transitioned_obj_name, "remote-object");
    assert_eq!(file_info.transition_version_id, "remote-version");
    assert_eq!(file_info.transition_tier, "COLD");
    assert_eq!(file_info.checksum, None, "an empty checksum is no checksum");
}

#[test]
fn a_delete_marker_becomes_a_deleted_file_info() {
    let mut stored = stored_marker();
    stored.meta_sys = sys(&[(key("replication-status"), "PENDING"), ("custom".to_string(), "value")]);
    let file_info = marker_version(stored).to_file_info("bucket", "object", true).unwrap();
    assert!(file_info.deleted);
    assert_eq!(file_info.version_id, MARKER_VERSION);
    assert_eq!(file_info.mod_time.unix_nanos(), 2_000 * SECOND);
    assert_eq!(file_info.metadata.get("custom").map(String::as_str), Some("value"));
    assert_eq!(file_info.replication_state.replication_status_internal, "PENDING");
    assert!(!file_info.tier_free_version());

    let null_marker = marker_version(XlMetaV2DeleteMarker { version_id: [0; 16], ..stored_marker() });
    assert_eq!(null_marker.to_file_info("bucket", "object", true).unwrap().version_id, "", "the null version has no id");
}

#[test]
fn a_free_version_reports_the_tiered_content_it_tracks() {
    let mut stored = stored_marker();
    stored.meta_sys = sys(&[
        (key("free-version"), ""),
        (META_TIER_NAME.clone(), "COLD"),
        (META_TIER_OBJ_NAME.clone(), "remote-object"),
        (META_TIER_VERSION_ID.clone(), "remote-version"),
    ]);
    let file_info = marker_version(stored).to_file_info("bucket", "object", true).unwrap();
    assert!(file_info.tier_free_version());
    assert_eq!(file_info.transition_tier, "COLD");
    assert_eq!(file_info.transitioned_obj_name, "remote-object");
    assert_eq!(file_info.transition_version_id, "remote-version");
}

#[test]
fn a_legacy_object_becomes_a_version_one_file_info() {
    let file_info = legacy_version(legacy_object()).to_file_info("bucket", "object", true).unwrap();
    assert!(file_info.xlv1);
    assert_eq!(file_info.data_dir, "legacy");
    assert_eq!((file_info.size, file_info.num_versions), (10, 1));
    assert_eq!(file_info.mod_time.unix_nanos(), 500 * SECOND);
    assert_eq!(file_info.metadata["etag"], "legacy-etag");
    assert_eq!(file_info.parts.len(), 1);

    let corrupt = legacy_version(XlMetaV1Object { version: "9".into(), ..legacy_object() });
    let error = corrupt.to_file_info("bucket", "object", true).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "{error:#}");
}

#[test]
fn a_version_of_an_unknown_type_has_no_file_info() {
    let error = XlMetaV2Version::default().to_file_info("bucket", "object", true).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound), "{error:#}");
}

#[test]
fn the_names_of_the_tier_keys_carry_the_internal_prefix() {
    for name in [&*META_TIER_STATUS, &*META_TIER_OBJ_NAME, &*META_TIER_VERSION_ID, &*META_TIER_NAME] {
        assert!(name.starts_with(RESERVED_METADATA_PREFIX_LOWER), "{name}");
    }
}

#[test]
fn the_version_ids_of_inline_data_and_data_directories_are_listed_per_object() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), marker(MARKER_VERSION, 2_000), object("", SECOND_DIR, 3_000)]);
    let mut listed = meta.get_data_dirs().unwrap();
    let mut expected = vec![FIRST_DIR.to_string(), SECOND_DIR.to_string(), FIRST_VERSION.to_string(), "null".to_string()];
    listed.sort();
    expected.sort();
    assert_eq!(listed, expected, "a delete marker has neither");
}

#[test]
fn a_storage_class_other_than_the_default_is_reported_in_either_metadata() {
    let mut stored = stored_object();
    stored.meta_user.insert("x-amz-storage-class".to_string(), "REDUCED_REDUNDANCY".to_string());
    stored.meta_sys.insert("x-amz-storage-class".to_string(), b"REDUCED_REDUNDANCY".to_vec());
    let file_info = object_version(stored).to_file_info("bucket", "object", false).unwrap();
    assert_eq!(file_info.metadata.get("x-amz-storage-class").map(String::as_str), Some("REDUCED_REDUNDANCY"));
}

use s3lite_types::cmd::NoDecrypter;
use s3lite_types::cmd::{ObjectInfo, ReplicateObjectInfo, TransitionedObject};
use s3lite_bucket_rules::internal::bucket::replication::{StatusType, VersionPurgeStatusType};
use s3lite_crypto::internal::crypto;
use std::collections::HashMap;
use crate::object_info_tests::object_an::{base64_of, checksum_blob, metadata, moment, part, sealed_user_defined, with_checksum};
use crate::object_info_tests::opens_everything::OpensEverything;
use crate::object_info_tests::fails_with::FailsWith;

// ---- copies ----

/// An object with every field of the logical object set, for the copy test.
fn fully_set_object() -> ObjectInfo {
    ObjectInfo {
        bucket: "b".into(),
        name: "o".into(),
        mod_time: moment(5),
        size: 9,
        is_dir: true,
        e_tag: "etag".into(),
        version_id: "v".into(),
        is_latest: true,
        delete_marker: true,
        transitioned_object: TransitionedObject { name: "remote".into(), ..Default::default() },
        ..fully_set_object_state()
    }
}

/// The restore, header, replication and bookkeeping fields of [`fully_set_object`].
fn fully_set_object_state() -> ObjectInfo {
    ObjectInfo {
        restore_expires: moment(6),
        restore_ongoing: true,
        content_type: "text/plain".into(),
        content_encoding: "gzip".into(),
        expires: moment(7),
        storage_class: "COLD".into(),
        replication_status: StatusType("FAILED".into()),
        user_tags: "k=v".into(),
        parts: vec![part(1, 4, 4)],
        metadata_only: true,
        version_only: true,
        key_rotation: true,
        acc_time: moment(8),
        legacy: true,
        version_purge_status: VersionPurgeStatusType("PENDING".into()),
        num_versions: 4,
        successor_mod_time: moment(9),
        replication_status_internal: "arn=FAILED;".into(),
        version_purge_status_internal: "arn=PENDING;".into(),
        user_defined: metadata(&[("k", "v")]),
        cache_control: "no-cache".into(),
        ..Default::default()
    }
}

#[test]
fn a_duplicate_of_an_object_copies_its_identity_parts_and_state() {
    let original = fully_set_object();
    let copy = original.duplicate();
    assert_eq!(serde_json::to_value(&copy).unwrap(), {
        // the copy leaves out only what is not part of the logical object: the cache control header
        let mut expected = serde_json::to_value(&original).unwrap();
        expected["CacheControl"] = serde_json::json!("");
        expected
    });
    assert_eq!(copy.parts.len(), 1);
    assert_eq!(copy.user_defined, original.user_defined);
}

#[test]
fn a_replication_entry_converts_to_a_partial_delete_marker_object() {
    let entry = ReplicateObjectInfo {
        name: "o".into(),
        bucket: "b".into(),
        version_id: "v".into(),
        mod_time: moment(3),
        user_tags: "k=v".into(),
        size: 5,
        actual_size: 8,
        replication_status: StatusType("PENDING".into()),
        replication_status_internal: "arn=PENDING;".into(),
        version_purge_status: VersionPurgeStatusType("PENDING".into()),
        version_purge_status_internal: "arn=PENDING;".into(),
        checksum: vec![1, 2],
        ..Default::default()
    };
    let info = entry.to_object_info();
    assert_eq!((info.name.as_str(), info.bucket.as_str(), info.version_id.as_str()), ("o", "b", "v"));
    assert_eq!((info.size, info.actual_size, info.mod_time), (5, Some(8), moment(3)));
    assert_eq!((info.replication_status.0.as_str(), info.replication_status_internal.as_str()), ("PENDING", "arn=PENDING;"));
    assert_eq!((info.version_purge_status.0.as_str(), info.version_purge_status_internal.as_str()), ("PENDING", "arn=PENDING;"));
    assert!(info.delete_marker && info.user_defined.is_empty());
    assert_eq!(info.checksum, vec![1, 2]);
}

#[test]
fn the_expiry_of_an_object_prints_in_the_http_date_format_when_it_is_set() {
    assert_eq!(ObjectInfo::default().expires_str(), "");
    let info = ObjectInfo { expires: moment(1_700_000_000), ..Default::default() };
    assert_eq!(info.expires_str(), "Tue, 14 Nov 2023 22:13:20 GMT");
}

#[test]
fn the_tier_statistics_of_an_object_count_the_latest_version_as_an_object() {
    let latest = ObjectInfo { size: 12, is_latest: true, ..Default::default() }.tier_stats();
    assert_eq!((latest.total_size, latest.num_versions, latest.num_objects), (12, 1, 1));
    let older = ObjectInfo { size: 3, ..Default::default() }.tier_stats();
    assert_eq!((older.total_size, older.num_versions, older.num_objects), (3, 1, 0));
}

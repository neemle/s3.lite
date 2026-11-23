use crate::cmd::meta_decrypter::{MetaDecrypter, NoDecrypter};
use crate::cmd::object_api_datatypes::{ObjectInfo, ReplicateObjectInfo, TransitionedObject};
use crate::cmd::xl_storage_format_v1::ObjectPartInfo;
use crate::domain::types::typed_errors::RequestError;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication::{StatusType, VersionPurgeStatusType};
use crate::internal::{crypto, hash};
use crate::reloc::api_errors::TamperError;
use crate::reloc::misc::{COMPRESSION_ALGORITHM_V1, COMPRESSION_ALGORITHM_V2};
use crate::reloc::replication::REPLICATION_RESET;
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::object_info_tests::object_an::{base64_of, checksum_blob, metadata, moment, part, sealed_user_defined, with_checksum};
use crate::object_info_tests::opens_everything::OpensEverything;
use crate::object_info_tests::fails_with::FailsWith;

#[test]
fn the_part_checksums_of_an_unencrypted_object_are_read_from_its_checksum() {
    let (blob, raw) = checksum_blob();
    let mut info = with_checksum(HashMap::new(), blob, 2);
    info.decrypt_stored_parts_checksums_with(&NoDecrypter);
    assert_eq!(info.parts[0].checksums.as_ref().unwrap()["CRC32"], base64_of(&raw[0]));
    assert_eq!(info.parts[1].checksums.as_ref().unwrap()["CRC32"], base64_of(&raw[1]));
}

#[test]
fn the_part_checksums_stay_empty_without_a_checksum_or_when_the_part_count_differs() {
    let (blob, _) = checksum_blob();
    let mut without = with_checksum(HashMap::new(), Vec::new(), 2);
    without.decrypt_stored_parts_checksums_with(&NoDecrypter);
    assert!(without.parts.iter().all(|part| part.checksums.is_none()));
    let mut three_parts = with_checksum(HashMap::new(), blob, 3);
    three_parts.decrypt_stored_parts_checksums_with(&NoDecrypter);
    assert!(three_parts.parts.iter().all(|part| part.checksums.is_none()), "two checksums cannot describe three parts");
}

#[test]
fn an_encrypted_checksum_is_opened_by_the_decrypter_and_stays_sealed_when_it_cannot() {
    let (blob, raw) = checksum_blob();
    let mut opened = with_checksum(sealed_user_defined(&[]), blob.clone(), 2);
    opened.decrypt_stored_parts_checksums_with(&OpensEverything);
    assert_eq!(opened.parts[1].checksums.as_ref().unwrap()["CRC32"], base64_of(&raw[1]));

    let mut no_decrypter = with_checksum(sealed_user_defined(&[]), blob.clone(), 2);
    no_decrypter.decrypt_stored_parts_checksums_with(&NoDecrypter);
    assert!(no_decrypter.parts.iter().all(|part| part.checksums.is_none()), "a caller without a decrypter shows nothing");

    // an SSE-C object needs the customer key, which this path does not hold: nothing is tried
    let ssec = metadata(&[(crypto::META_SEALED_KEY_SSEC, "sealed")]);
    let mut customer_key = with_checksum(ssec, blob.clone(), 2);
    customer_key.decrypt_stored_parts_checksums_with(&OpensEverything);
    assert!(customer_key.parts.iter().all(|part| part.checksums.is_none()));
    assert_eq!(customer_key.checksum, blob, "the sealed checksum stays on the object");
}

#[test]
fn a_decrypter_that_fails_leaves_the_checksum_sealed_and_a_wrong_key_is_not_logged() {
    let (blob, _) = checksum_blob();
    let failures: [fn() -> anyhow::Error; 2] = [|| anyhow::anyhow!("kms unreachable"), || anyhow::Error::new(crypto::SseError::SecretKeyMismatch)];
    for failure in failures {
        let mut info = with_checksum(sealed_user_defined(&[]), blob.clone(), 2);
        info.decrypt_stored_parts_checksums_with(&FailsWith(failure));
        assert!(info.parts.iter().all(|part| part.checksums.is_none()));
        assert_eq!(info.checksum, blob);
    }
}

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

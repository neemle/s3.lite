//! The behaviour of `ObjectInfo` (lifecycle options, replication state, actual and decrypted sizes, multipart detection,
//! the sealed part checksums) and its copies.
use anyhow::anyhow;
use crate::cmd::meta_decrypter::{MetaDecrypter, NoDecrypter};
use crate::cmd::object_api_datatypes::{ObjectInfo, ReplicateObjectInfo, TransitionedObject};
use crate::cmd::xl_storage_format_v1::ObjectPartInfo;
use crate::domain::types::typed_errors::RequestError;
use crate::reloc::misc::{COMPRESSION_ALGORITHM_V1, COMPRESSION_ALGORITHM_V2};
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication::{StatusType, VersionPurgeStatusType};
use crate::internal::crypto;
use crate::internal::hash;
use crate::reloc::api_errors::TamperError;
use crate::reloc::replication::REPLICATION_RESET;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn moment(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(seconds, 0)
}

fn metadata(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn part(number: usize, size: i64, actual_size: i64) -> ObjectPartInfo {
    ObjectPartInfo { number, size, actual_size, ..Default::default() }
}

/// A size that encrypts to `plain` bytes of payload: header and tag are 32 bytes around it.
const SEALED_OVERHEAD: i64 = 32;

fn sealed_user_defined(extra: &[(&str, &str)]) -> HashMap<String, String> {
    let mut user_defined = metadata(&[(crypto::META_SEALED_KEY_S3, "sealed")]);
    user_defined.extend(extra.iter().map(|(key, value)| (key.to_string(), value.to_string())));
    user_defined
}

#[test]
fn the_lifecycle_options_carry_what_the_scanner_reads_of_the_object() {
    let info = ObjectInfo {
        name: "logs/a.txt".into(),
        user_tags: "k=v".into(),
        version_id: "v1".into(),
        mod_time: moment(10),
        size: 7,
        is_latest: true,
        num_versions: 3,
        delete_marker: true,
        successor_mod_time: moment(20),
        restore_ongoing: true,
        restore_expires: moment(30),
        transitioned_object: TransitionedObject { status: "complete".into(), ..Default::default() },
        user_defined: metadata(&[("a", "b")]),
        version_purge_status: VersionPurgeStatusType("PENDING".into()),
        replication_status: StatusType("COMPLETED".into()),
        ..Default::default()
    };
    let opts = info.to_lifecycle_opts();
    assert_eq!((opts.name.as_str(), opts.user_tags.as_str(), opts.version_id.as_str()), ("logs/a.txt", "k=v", "v1"));
    assert_eq!((opts.mod_time, opts.size, opts.is_latest, opts.num_versions, opts.delete_marker), (moment(10), 7, true, 3, true));
    assert_eq!((opts.successor_mod_time, opts.restore_ongoing, opts.restore_expires), (moment(20), true, moment(30)));
    assert_eq!(opts.transition_status, "complete");
    assert_eq!(opts.user_defined, metadata(&[("a", "b")]));
    assert_eq!(opts.version_purge_status.0, "PENDING");
    assert_eq!(opts.replication_status.0, "COMPLETED");
}

#[test]
fn an_object_is_remote_when_it_is_transitioned_and_not_restored_on_disk() {
    let mut info = ObjectInfo::default();
    assert!(!info.is_remote(), "never transitioned");
    info.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.to_string();
    assert!(info.is_remote(), "transitioned without a restore");
    info.user_defined = metadata(&[("x-amz-restore", "ongoing-request=\"true\"")]);
    assert!(info.is_remote(), "the restore is still running");
    info.user_defined = metadata(&[("x-amz-restore", "ongoing-request=\"false\", expiry-date=\"Fri, 21 Dec 2999 00:00:00 GMT\"")]);
    assert!(!info.is_remote(), "restored, the data is on disk");
}

#[test]
fn the_replication_state_is_rebuilt_from_the_internal_strings_and_the_reset_metadata() {
    let info = ObjectInfo {
        replication_status_internal: "arn1=COMPLETED;arn2=FAILED;".into(),
        version_purge_status_internal: "arn1=PENDING;".into(),
        replication_decision: "arn1=true;false;arn1;;".into(),
        user_defined: metadata(&[
            (&format!("{}{}-arn1", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET), "reset-id;2024"),
            (&format!("{}{}-", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET), "empty arn"),
            ("content-type", "text/plain"),
        ]),
        ..Default::default()
    };
    let state = info.replication_state();
    assert_eq!(state.replication_status_internal, "arn1=COMPLETED;arn2=FAILED;");
    assert_eq!(state.version_purge_status_internal, "arn1=PENDING;");
    assert_eq!(state.replicate_decision_str, "arn1=true;false;arn1;;");
    assert_eq!(state.targets.len(), 2);
    assert_eq!(state.targets["arn2"].0, "FAILED");
    assert_eq!(state.purge_targets["arn1"].0, "PENDING");
    assert_eq!(state.reset_statuses_map.get("arn1").map(String::as_str), Some("reset-id;2024"));
    assert_eq!(state.reset_statuses_map.get("").map(String::as_str), Some("empty arn"));
    assert_eq!(state.reset_statuses_map.len(), 2, "the content type is no reset status");
}

#[test]
fn the_status_of_one_replication_target_is_read_from_the_internal_string() {
    let internal = "arn1=COMPLETED;arn2=FAILED;";
    let info = ObjectInfo { replication_status_internal: internal.into(), ..Default::default() };
    assert_eq!(info.target_replication_status("arn2").0, "FAILED");
    assert_eq!(info.target_replication_status("arn1").0, "COMPLETED");
    assert_eq!(info.target_replication_status("arn3").0, "");
    let replicate = ReplicateObjectInfo { replication_status_internal: internal.into(), ..Default::default() };
    assert_eq!(replicate.target_replication_status("arn1").0, "COMPLETED");
    assert_eq!(replicate.target_replication_status("missing").0, "");
}

#[test]
fn an_object_is_compressed_with_a_known_scheme_or_it_is_an_error() {
    let key = format!("{}compression", RESERVED_METADATA_PREFIX);
    let mut info = ObjectInfo::default();
    assert!(!info.is_compressed());
    assert!(!info.is_compressed_ok().unwrap());
    for scheme in [COMPRESSION_ALGORITHM_V1, COMPRESSION_ALGORITHM_V2] {
        info.user_defined = HashMap::from([(key.clone(), scheme.to_string())]);
        assert!(info.is_compressed());
        assert!(info.is_compressed_ok().unwrap(), "{scheme}");
    }
    info.user_defined = HashMap::from([(key, "zip".to_string())]);
    assert!(info.is_compressed());
    assert_eq!(info.is_compressed_ok().unwrap_err().to_string(), "unknown compression scheme: zip");
}

#[test]
fn the_actual_size_is_the_recorded_one_before_any_derived_one() {
    let recorded = ObjectInfo { actual_size: Some(11), size: 5, ..Default::default() };
    assert_eq!(recorded.get_actual_size().unwrap(), 11);
    let plain = ObjectInfo { size: 5, ..Default::default() };
    assert_eq!(plain.get_actual_size().unwrap(), 5);
}

#[test]
fn the_actual_size_of_a_compressed_object_comes_from_its_metadata_or_its_parts() {
    let compressed = |size: i64, parts: Vec<ObjectPartInfo>, extra: &[(&str, &str)]| {
        let mut user_defined = metadata(&[(&format!("{}compression", RESERVED_METADATA_PREFIX), COMPRESSION_ALGORITHM_V2)]);
        user_defined.extend(extra.iter().map(|(key, value)| (key.to_string(), value.to_string())));
        ObjectInfo { size, parts, user_defined, ..Default::default() }
    };
    let actual_size_key = format!("{}actual-size", RESERVED_METADATA_PREFIX);
    assert_eq!(compressed(3, vec![], &[(&actual_size_key, "100")]).get_actual_size().unwrap(), 100);
    assert_eq!(compressed(3, vec![part(1, 2, 40), part(2, 1, 60)], &[]).get_actual_size().unwrap(), 100);
    assert_eq!(compressed(0, vec![], &[]).get_actual_size().unwrap(), 0, "an empty object has no parts to add up");
    let invalid = |object: ObjectInfo| s3lite_errkit::has(&object.get_actual_size().unwrap_err(), &RequestError::InvalidDecompressedSize);
    assert!(invalid(compressed(3, vec![], &[(&actual_size_key, "x")])), "a recorded size must be a number");
    assert!(invalid(compressed(3, vec![], &[])), "a stored object without parts cannot be empty when decompressed");
}

#[test]
fn the_actual_size_of_an_encrypted_object_comes_from_its_metadata_or_its_payload() {
    let actual_size_key = format!("{}actual-size", RESERVED_METADATA_PREFIX);
    let encrypted = |size: i64, extra: &[(&str, &str)]| ObjectInfo { size, user_defined: sealed_user_defined(extra), ..Default::default() };
    assert_eq!(encrypted(5, &[(&actual_size_key, "42")]).get_actual_size().unwrap(), 42);
    assert_eq!(encrypted(10 + SEALED_OVERHEAD, &[]).get_actual_size().unwrap(), 10);
    assert_eq!(encrypted(0, &[]).get_actual_size().unwrap(), 0, "an empty encrypted object");
    let tampered = |object: ObjectInfo| s3lite_errkit::has(&object.get_actual_size().unwrap_err(), &TamperError::ObjectTampered);
    assert!(tampered(encrypted(5, &[(&actual_size_key, "x")])), "a recorded size must be a number");
    assert!(tampered(encrypted(5, &[])), "a payload shorter than header and tag cannot be decrypted");
    let emptied_parts = ObjectInfo { size: 5, parts: vec![part(1, 0, 0)], user_defined: sealed_user_defined(&[(crypto::META_MULTIPART, "")]), e_tag: "etag-1".into(), ..Default::default() };
    assert!(tampered(emptied_parts), "parts that decrypt to nothing cannot hold the data of the object");
}

#[test]
fn an_unencrypted_object_has_no_decrypted_size() {
    let (size, error) = ObjectInfo { size: 10, ..Default::default() }.decrypted_size();
    assert_eq!(size, -1);
    assert_eq!(error.unwrap().to_string(), "Cannot compute decrypted size of an unencrypted object");
}

#[test]
fn the_decrypted_size_of_a_single_stream_object_subtracts_header_and_tag() {
    let info = ObjectInfo { size: 100 + SEALED_OVERHEAD, user_defined: sealed_user_defined(&[]), e_tag: "e".repeat(32), ..Default::default() };
    let (size, error) = info.decrypted_size();
    assert_eq!((size, error.is_none()), (100, true));
    let too_short = ObjectInfo { size: 5, ..info };
    let (size, error) = too_short.decrypted_size();
    assert_eq!(size, 0);
    assert!(s3lite_errkit::has(&error.unwrap(), &TamperError::ObjectTampered));
}

#[test]
fn the_decrypted_size_of_a_multipart_object_adds_up_its_parts() {
    let multipart = |parts: Vec<ObjectPartInfo>, e_tag: &str| ObjectInfo {
        parts,
        e_tag: e_tag.into(),
        size: 999,
        user_defined: sealed_user_defined(&[(crypto::META_MULTIPART, "")]),
        ..Default::default()
    };
    let parts = vec![part(1, 10 + SEALED_OVERHEAD, 0), part(2, 20 + SEALED_OVERHEAD, 0)];
    assert!(multipart(parts.clone(), "etag-2").is_multipart());
    let (size, error) = multipart(parts.clone(), "etag-2").decrypted_size();
    assert_eq!((size, error.is_none()), (30, true));
    // the entity tag of a single stream object is the 32 character md5: the parts are the erasure code's own
    assert!(!multipart(parts.clone(), &"a".repeat(32)).is_multipart());
    let (size, error) = multipart(parts.clone(), &"a".repeat(32)).decrypted_size();
    assert_eq!((size, error.is_none()), (999 - SEALED_OVERHEAD, true), "such an object is judged by its own size");
    // a part that cannot be decrypted makes the object a single stream, which is then judged by its own size
    let broken = vec![part(1, 5, 0)];
    assert!(!multipart(broken.clone(), "etag-1").is_multipart());
    let (size, error) = multipart(broken, "etag-1").decrypted_size();
    assert_eq!((size, error.is_none()), (999 - SEALED_OVERHEAD, true));
}

#[test]
fn only_a_multipart_marked_encrypted_object_is_multipart_by_its_parts() {
    let plain = |e_tag: &str| ObjectInfo { e_tag: e_tag.into(), ..Default::default() };
    assert!(plain("abc-3").is_multipart());
    assert!(!plain(&"d".repeat(32)).is_multipart());
    let sealed_single = ObjectInfo { user_defined: sealed_user_defined(&[]), e_tag: "abc-3".into(), ..Default::default() };
    assert!(!sealed_single.is_multipart(), "an encrypted object without the multipart mark is a single stream");
}

#[test]
fn the_kms_key_of_an_object_is_an_arn_even_when_stored_bare() {
    let info = |key: &str| ObjectInfo { user_defined: metadata(&[(crypto::META_KEY_ID, key)]), ..Default::default() };
    assert_eq!(info("my-key").kms_key_id(), "arn:aws:kms:my-key");
    assert_eq!(info("arn:aws:kms:other").kms_key_id(), "arn:aws:kms:other");
    assert_eq!(ObjectInfo::default().kms_key_id(), "");
}

#[test]
fn a_tiered_version_that_is_not_a_free_version_refuses_a_purge_of_its_key() {
    let tiered = |free_version: bool, status: &str, tier: &str, name: &str| ObjectInfo {
        transitioned_object: TransitionedObject { free_version, status: status.into(), tier: tier.into(), name: name.into(), ..Default::default() },
        ..Default::default()
    };
    assert!(!tiered(false, "", "", "").delete_all_tier_refuses());
    assert!(tiered(false, "pending", "", "").delete_all_tier_refuses());
    assert!(tiered(false, "", "COLD", "").delete_all_tier_refuses());
    assert!(tiered(false, "", "", "remote-object").delete_all_tier_refuses());
    assert!(!tiered(true, "complete", "COLD", "remote-object").delete_all_tier_refuses(), "a free version only records the remote object");
}

// ---- the sealed part checksums ----

/// Two part checksums (CRC32 of a composite upload) serialized the way CompleteMultipartUpload stores them.
fn checksum_blob() -> (Vec<u8>, [[u8; 4]; 2]) {
    let raw = [[1u8, 2, 3, 4], [5u8, 6, 7, 8]];
    let combined = raw.concat();
    let checksum_type = hash::CHECKSUM_CRC32 | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
    let blob = hash::new_checksum_from_data(checksum_type, &combined).unwrap().append_to(Vec::new(), Some(&combined));
    (blob, raw)
}

fn base64_of(bytes: &[u8]) -> String {
    base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)
}

struct OpensEverything;

impl MetaDecrypter for OpensEverything {
    fn decrypt_object_meta(&self, _object_info: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        assert!(ssec_key.is_empty() && base_key == "object-checksum");
        Ok(input)
    }
}

struct FailsWith(fn() -> anyhow::Error);

impl MetaDecrypter for FailsWith {
    fn decrypt_object_meta(&self, _object_info: &ObjectInfo, _ssec_key: &[u8], _base_key: &str, _input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err((self.0)())
    }
}

fn with_checksum(user_defined: HashMap<String, String>, checksum: Vec<u8>, part_count: usize) -> ObjectInfo {
    ObjectInfo { user_defined, checksum, parts: (1..=part_count).map(|number| part(number, 10, 10)).collect(), ..Default::default() }
}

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

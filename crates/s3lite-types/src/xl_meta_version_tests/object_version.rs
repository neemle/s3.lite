use crate::cmd::xl_storage_format_v2::constants::DELETE_TYPE;
use crate::cmd::xl_storage_format_v2::constants::HIGHWAY_HASH;
use crate::cmd::xl_storage_format_v2::constants::INVALID_ERASURE_ALGO;
use crate::cmd::xl_storage_format_v2::constants::LEGACY_TYPE;
use crate::cmd::xl_storage_format_v2::constants::REED_SOLOMON;
use crate::cmd::xl_storage_format_v2::version_type::VersionType;
use crate::cmd::xl_storage_format_v2::constants::XL_FLAG_INLINE_DATA;
use crate::cmd::xl_storage_format_v2::xl_flags::XlFlags;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_delete_marker::XlMetaV2DeleteMarker;
use crate::cmd::xl_storage_format_v2::constants::SIGNATURE_ERR;
use crate::cmd::xl_storage_format_v2::constants::INVALID_CHECKSUM_ALGO;
use crate::internal::http as xhttp;
use s3lite_msgp as msgp;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object, XlMetaV1ObjectSrv};
use crate::cmd::xl_storage_format_v2::{

    META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, OBJECT_TYPE,

    XlMetaV2Object, XlMetaV2Version,
};
use crate::xl_meta_fixtures_tests::{FIRST_DIR, FIRST_VERSION, MARKER_VERSION, key, transitioned, version_bytes};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::xl_meta_version_tests::constants::SECOND;

pub(super) fn stored_object() -> XlMetaV2Object {
    XlMetaV2Object {
        version_id: version_bytes(FIRST_VERSION),
        data_dir: version_bytes(FIRST_DIR),
        erasure_algorithm: REED_SOLOMON,
        erasure_m: 2,
        erasure_n: 2,
        erasure_block_size: 1 << 20,
        erasure_index: 3,
        erasure_dist: vec![1, 2, 3, 4],
        bitrot_checksum_algo: HIGHWAY_HASH,
        part_numbers: vec![1, 2],
        part_e_tags: msgp::Nilable::new(vec!["etag-1".to_string(), "etag-2".to_string()]),
        part_sizes: vec![6, 4],
        part_actual_sizes: msgp::Nilable::new(vec![6, 4]),
        part_indices: msgp::Nilable::new(vec![vec![7], Vec::new()]),
        size: 10,
        mod_time: 1_000 * SECOND,
        meta_sys: msgp::Nilable::make(),
        meta_user: msgp::Nilable::make(),
        ..Default::default()
    }
}

pub(super) fn object_version(object: XlMetaV2Object) -> XlMetaV2Version {
    XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(object)), written_by_version: 7, ..Default::default() }
}

pub(super) fn stored_marker() -> XlMetaV2DeleteMarker {
    XlMetaV2DeleteMarker { version_id: version_bytes(MARKER_VERSION), mod_time: 2_000 * SECOND, meta_sys: msgp::Nilable::make() }
}

pub(super) fn marker_version(marker: XlMetaV2DeleteMarker) -> XlMetaV2Version {
    XlMetaV2Version { type_: DELETE_TYPE, delete_marker: Some(Box::new(marker)), ..Default::default() }
}

pub(super) fn legacy_object() -> XlMetaV1Object {
    XlMetaV1Object {
        version: "1.0.1".into(),
        format: "xl".into(),
        stat: StatInfo { size: 10, mod_time: Timestamp::from_secs_nanos(500, 0), ..Default::default() },
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            checksums: Vec::new(),
        },
        meta: Some(HashMap::from([("etag".to_string(), "legacy-etag".to_string())])),
        parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, ..Default::default() }],
        data_dir: "legacy".into(),
        ..Default::default()
    }
}

pub(super) fn legacy_version(object: XlMetaV1Object) -> XlMetaV2Version {
    XlMetaV2Version { type_: LEGACY_TYPE, object_v1: Some(Box::new(object)), ..Default::default() }
}

pub(super) fn sys(entries: &[(String, &str)]) -> msgp::Nilable<IndexMap<String, Vec<u8>>> {
    msgp::Nilable::new(entries.iter().map(|(name, value)| (name.clone(), value.as_bytes().to_vec())).collect())
}

#[test]
fn only_a_complete_version_of_a_known_type_is_valid() {
    assert!(object_version(stored_object()).valid());
    assert!(marker_version(stored_marker()).valid());
    assert!(legacy_version(legacy_object()).valid());

    assert!(!XlMetaV2Version::default().valid(), "no type");
    assert!(!XlMetaV2Version { type_: VersionType(9), ..Default::default() }.valid(), "unknown type");
    assert!(!XlMetaV2Version { type_: OBJECT_TYPE, ..Default::default() }.valid(), "an object type without an object");
    assert!(!XlMetaV2Version { type_: DELETE_TYPE, ..Default::default() }.valid());
    assert!(!XlMetaV2Version { type_: LEGACY_TYPE, ..Default::default() }.valid());
}

#[test]
fn a_version_with_an_invalid_field_is_not_valid() {
    assert!(!object_version(XlMetaV2Object { erasure_algorithm: INVALID_ERASURE_ALGO, ..stored_object() }).valid());
    assert!(!object_version(XlMetaV2Object { bitrot_checksum_algo: INVALID_CHECKSUM_ALGO, ..stored_object() }).valid());
    assert!(!object_version(XlMetaV2Object { erasure_m: 1, erasure_n: 2, ..stored_object() }).valid(), "more parity than data");
    assert!(!object_version(XlMetaV2Object { mod_time: 0, ..stored_object() }).valid());
    assert!(!marker_version(XlMetaV2DeleteMarker { mod_time: 0, ..stored_marker() }).valid());
    assert!(!legacy_version(XlMetaV1Object { format: "other".into(), ..legacy_object() }).valid());
}

#[test]
fn a_version_tells_its_id_time_and_data_directory_by_type() {
    let object = object_version(stored_object());
    assert_eq!(object.get_version_id(), version_bytes(FIRST_VERSION));
    assert_eq!(object.get_mod_time().unix_nanos(), 1_000 * SECOND);
    assert_eq!(object.get_data_dir(), FIRST_DIR);

    let marker = marker_version(stored_marker());
    assert_eq!(marker.get_version_id(), version_bytes(MARKER_VERSION));
    assert_eq!(marker.get_mod_time().unix_nanos(), 2_000 * SECOND);
    assert_eq!(marker.get_data_dir(), "", "a delete marker has no data");
}

#[test]
fn a_legacy_or_unknown_version_tells_its_id_time_and_data_directory() {
    let legacy = legacy_version(legacy_object());
    assert_eq!(legacy.get_version_id(), [0; 16], "a legacy object is the null version");
    assert_eq!(legacy.get_mod_time().unix_nanos(), 500 * SECOND);
    assert_eq!(legacy.get_data_dir(), "legacy");

    let unknown = XlMetaV2Version::default();
    assert_eq!(unknown.get_version_id(), [0; 16]);
    assert_eq!(unknown.get_mod_time().unix_nanos(), Timestamp::default().unix_nanos());
    assert_eq!(unknown.get_signature(), SIGNATURE_ERR);
    assert_eq!(unknown.get_data_dir(), "");
    let invalid_legacy = XlMetaV2Version { type_: LEGACY_TYPE, ..Default::default() };
    assert_eq!(invalid_legacy.get_data_dir(), "", "a version that is not valid has no data directory");
}

#[test]
fn the_signature_ignores_what_differs_between_the_drives_of_a_set() {
    let base = object_version(stored_object());
    let other_drive = object_version(XlMetaV2Object { erasure_index: 1, ..stored_object() });
    assert_eq!(base.get_signature(), other_drive.get_signature(), "the erasure index differs per drive");

    let without_tags = object_version(XlMetaV2Object { part_e_tags: msgp::Nilable::nil(), part_actual_sizes: msgp::Nilable::nil(), ..stored_object() });
    let empty_tags = object_version(XlMetaV2Object {
        part_e_tags: msgp::Nilable::new(vec![String::new(), String::new()]),
        part_actual_sizes: msgp::Nilable::new(Vec::new()),
        ..stored_object()
    });
    assert_eq!(without_tags.get_signature(), empty_tags.get_signature(), "nil and empty tags are the same");
    assert_ne!(base.get_signature(), without_tags.get_signature());

    let mut changed = stored_object();
    changed.size += 1;
    assert_ne!(base.get_signature(), object_version(changed).get_signature());
    let mut with_user = stored_object();
    with_user.meta_user.insert("k".to_string(), "v".to_string());
    assert_ne!(base.get_signature(), object_version(with_user).get_signature(), "the user metadata is part of it");
    let mut with_system = stored_object();
    with_system.meta_sys.insert("k".to_string(), vec![1]);
    assert_ne!(base.get_signature(), object_version(with_system).get_signature(), "the system metadata is part of it");
}

#[test]
fn the_signature_of_a_marker_or_a_legacy_object_ignores_the_drive_as_well() {
    let marker = stored_marker();
    let mut other_marker = stored_marker();
    other_marker.meta_sys.insert("k".to_string(), vec![1]);
    assert_ne!(marker_version(marker.clone()).get_signature(), marker_version(other_marker).get_signature());
    assert_eq!(marker_version(marker.clone()).get_signature(), marker.signature());

    let legacy = legacy_object();
    let other_drive = XlMetaV1Object { erasure: ErasureInfo { index: 4, ..legacy.erasure.clone() }, srv: XlMetaV1ObjectSrv { release: "other".into() }, ..legacy.clone() };
    assert_eq!(legacy.signature(), other_drive.signature());
    let other_meta = XlMetaV1Object { meta: Some(HashMap::from([("etag".to_string(), "changed".to_string())])), ..legacy.clone() };
    assert_ne!(legacy.signature(), other_meta.signature());
    assert_eq!(legacy_version(legacy.clone()).get_signature(), legacy.signature());
}

#[test]
fn the_header_of_a_version_summarizes_it() {
    let object = object_version(stored_object());
    let header = object.header();
    assert_eq!((header.version_id, header.mod_time, header.type_), (version_bytes(FIRST_VERSION), 1_000 * SECOND, OBJECT_TYPE));
    assert_eq!((header.ec_m, header.ec_n), (2, 2));
    assert_eq!(header.signature, object.get_signature());
    assert!(header.uses_data_dir() && !header.free_version());
    assert_eq!(header.flags & XL_FLAG_INLINE_DATA, XlFlags(0));

    let mut inline = stored_object();
    inline.meta_sys = sys(&[(key("inline-data"), "true")]);
    let header = object_version(inline).header();
    assert_eq!(header.flags & XL_FLAG_INLINE_DATA, XL_FLAG_INLINE_DATA);

    let mut tiered = stored_object();
    tiered.meta_sys = sys(&[(META_TIER_STATUS.clone(), "complete")]);
    assert!(!object_version(tiered).header().uses_data_dir(), "a tiered object keeps no data directory");

    let marker = marker_version(stored_marker()).header();
    assert_eq!((marker.type_, marker.ec_m, marker.ec_n), (DELETE_TYPE, 0, 0));
    let mut free = stored_marker();
    free.meta_sys = sys(&[(key("free-version"), "")]);
    assert!(marker_version(free).header().free_version());
}

#[test]
fn a_transitioned_object_uses_its_data_directory_only_while_a_restored_copy_is_on_disk() {
    let mut tiered = stored_object();
    assert!(tiered.uses_data_dir(), "not transitioned");
    tiered.meta_sys = sys(&[(META_TIER_STATUS.clone(), "complete")]);
    assert!(!tiered.uses_data_dir());
    tiered.meta_user.insert(xhttp::AMZ_RESTORE.to_string(), "ongoing-request=\"false\", expiry-date=\"Fri, 21 Dec 2099 00:00:00 GMT\"".to_string());
    assert!(tiered.uses_data_dir(), "the restored copy is on disk");
    // The same key in the upstream spelling is found as well.
    let mut upstream = stored_object();
    upstream.meta_sys = sys(&[("x-minio-internal-transition-status".to_string(), "complete")]);
    assert!(!upstream.uses_data_dir());
}

#[test]
fn inline_data_is_marked_in_the_system_metadata_and_can_be_cleared() {
    let mut inline = stored_object();
    assert!(!inline.inline_data());
    inline.meta_sys = sys(&[(key("inline-data"), "true"), ("x-minio-internal-inline-data".to_string(), "true"), ("keep".to_string(), "me")]);
    assert!(inline.inline_data());
    inline.reset_inline_data();
    assert!(!inline.inline_data());
    assert_eq!(inline.meta_sys.keys().collect::<Vec<_>>(), ["keep"], "both spellings are removed");
}

#[test]
fn the_transition_state_is_recorded_and_the_restore_headers_removed() {
    let mut object = stored_object();
    object.meta_user.insert(xhttp::AMZ_RESTORE.to_string(), "r".to_string());
    object.meta_user.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "3".to_string());
    object.meta_user.insert(xhttp::AMZ_RESTORE_REQUEST_DATE.to_string(), "d".to_string());
    object.meta_user.insert("keep".to_string(), "me".to_string());
    object.remove_restore_hdrs();
    assert_eq!(object.meta_user.keys().collect::<Vec<_>>(), ["keep"]);

    object.set_transition(&transitioned(FIRST_VERSION, FIRST_DIR, 1));
    let text = |name: &String| String::from_utf8(object.meta_sys[name].clone()).unwrap();
    assert_eq!(text(&META_TIER_STATUS), "complete");
    assert_eq!(text(&META_TIER_OBJ_NAME), "remote-object");
    assert_eq!(text(&META_TIER_VERSION_ID), "remote-version");
    assert_eq!(text(&META_TIER_NAME), "COLD");
}

/// An object version with user and system metadata of every kind the conversion keeps or drops, and a version written by 42.
pub(super) fn rich_object_version() -> XlMetaV2Version {
    let mut stored = stored_object();
    stored.meta_user.insert("content-type".to_string(), "text/plain".to_string());
    stored.meta_user.insert(xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH.to_string(), "10".to_string());
    stored.meta_user.insert(xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5.to_string(), "md5".to_string());
    stored.meta_user.insert("x-amz-storage-class".to_string(), "STANDARD".to_string());
    stored.meta_sys.insert(key("tier-free-versionID"), b"free".to_vec());
    stored.meta_sys.insert(key("tier-free-marker"), Vec::new());
    stored.meta_sys.insert("x-amz-storage-class".to_string(), b"STANDARD".to_vec());
    stored.meta_sys.insert(key("actual-size"), b"10".to_vec());
    stored.meta_sys.insert("not-internal".to_string(), b"dropped".to_vec());
    stored.meta_sys.insert(key("crc"), vec![1, 2, 3]);
    XlMetaV2Version { written_by_version: 42, ..object_version(stored) }
}

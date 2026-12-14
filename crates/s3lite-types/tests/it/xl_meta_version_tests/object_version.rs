use s3lite_types::cmd::DELETE_TYPE;
use s3lite_types::cmd::HIGHWAY_HASH;
use crate::stored_constants::INVALID_ERASURE_ALGO;
use s3lite_types::cmd::LEGACY_TYPE;
use s3lite_types::cmd::REED_SOLOMON;
use s3lite_types::cmd::VersionType;
use s3lite_types::cmd::XL_FLAG_INLINE_DATA;
use s3lite_types::cmd::XlFlags;
use s3lite_types::cmd::XlMetaV2DeleteMarker;
use crate::stored_constants::SIGNATURE_ERR;
use crate::stored_constants::INVALID_CHECKSUM_ALGO;
use s3lite_http::internal::http as xhttp;
use s3lite_msgp as msgp;
use s3lite_types::cmd::{ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object, XlMetaV1ObjectSrv};
use s3lite_types::cmd::{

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

use s3lite_msgp as msgp;
use crate::cmd::HIGHWAY_HASH256_S;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::{
    ChecksumInfo, ErasureInfo, ObjectPartInfo, XlMetaV1Object, is_xl_meta_erasure_info_valid,
    is_xl_meta_format_valid,
};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, HIGHWAY_HASH, OBJECT_TYPE, REED_SOLOMON, XL_FLAG_FREE_VERSION, XL_HEADER_VERSION,
    XL_META_VERSION, XlMetaV2, XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2Version,
    XlMetaV2VersionHeader,
};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, encoded, key, object, stored_version, version_bytes,
    with_meta_version,
};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use crate::xl_meta_formats_tests::constants::WINDOW;
use crate::xl_meta_formats_tests::header_version::{compressed_object, indexes_after_load, marker_with, sys_text};

#[test]
fn the_timestamps_of_a_marker_are_stored_as_utc_when_a_file_of_metadata_version_one_is_loaded() {
    let name = key("replication-timestamp");
    let mut meta = XlMetaV2::default();
    meta.insert_version(marker_with(&[(&name, "2024-01-02T03:04:05+02:00")])).unwrap();
    let before = meta.versions[0].meta.clone();
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&meta), 1)).unwrap();
    assert_ne!(loaded.versions[0].meta, before, "rewritten");
    let mut raw = XlMetaV2Version::default();
    raw.unmarshal_v(XL_META_VERSION, &loaded.versions[0].meta).unwrap();
    assert_eq!(sys_text(&raw, &name).as_deref(), Some("2024-01-02T01:04:05Z"));

    // The replica timestamp is rewritten too; a marker without any timestamp is not touched.
    let replica = key("replica-timestamp");
    let mut replica_meta = XlMetaV2::default();
    replica_meta.insert_version(marker_with(&[(&replica, "2024-01-02T03:04:05+02:00")])).unwrap();
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&replica_meta), 1)).unwrap();
    assert_ne!(loaded.versions[0].meta, replica_meta.versions[0].meta);
    let mut plain = XlMetaV2::default();
    plain.insert_version(marker_with(&[("other", "v")])).unwrap();
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&plain), 1)).unwrap();
    assert_eq!(loaded.versions[0].meta, plain.versions[0].meta);
    // Metadata version 2 is left alone.
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&meta), 2)).unwrap();
    assert_eq!(loaded.versions[0].meta, before);
}

fn sample_erasure() -> ErasureInfo {
    ErasureInfo {
        algorithm: "ReedSolomon".into(),
        data_blocks: 4,
        parity_blocks: 2,
        block_size: 1 << 20,
        index: 1,
        distribution: vec![1, 2, 3, 4, 5, 6],
        checksums: Vec::new(),
    }
}

#[test]
fn erasure_layouts_are_equal_when_algorithm_blocks_size_and_distribution_agree() {
    let layout = sample_erasure();
    let other_drive = ErasureInfo { index: 5, checksums: vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: vec![1] }], ..layout.clone() };
    assert!(layout.equal(&other_drive), "the drive and the checksums are not part of it");
    assert!(!layout.equal(&ErasureInfo { algorithm: "other".into(), ..layout.clone() }));
    assert!(!layout.equal(&ErasureInfo { data_blocks: 5, ..layout.clone() }));
    assert!(!layout.equal(&ErasureInfo { parity_blocks: 3, ..layout.clone() }));
    assert!(!layout.equal(&ErasureInfo { block_size: 1 << 10, ..layout.clone() }));
    assert!(!layout.equal(&ErasureInfo { distribution: vec![1, 2, 3], ..layout.clone() }));
    assert!(!layout.equal(&ErasureInfo { distribution: vec![1, 2, 3, 4, 6, 5], ..layout.clone() }));
}

#[test]
fn a_checksum_is_written_and_read_as_json_with_the_part_in_its_name() {
    let checksum = ChecksumInfo { part_number: 3, algorithm: HIGHWAY_HASH256_S, hash: vec![0xde, 0xad] };
    let json = serde_json::to_string(&checksum).unwrap();
    assert_eq!(json, r#"{"name":"part.3","algorithm":"highwayhash256S","hash":"dead"}"#);
    let back: ChecksumInfo = serde_json::from_str(&json).unwrap();
    assert_eq!((back.part_number, back.algorithm, back.hash), (3, HIGHWAY_HASH256_S, vec![0xde, 0xad]));
}

#[test]
fn a_checksum_that_cannot_be_read_names_the_reason() {
    let read = |json: &str| ChecksumInfo::default().unmarshal_json(json.as_bytes()).unwrap_err().to_string();
    assert_eq!(read(r#"{"name":"file.1","algorithm":"highwayhash256S","hash":"dead"}"#), "input does not match format");
    assert!(read(r#"{"name":"part.x","algorithm":"highwayhash256S","hash":"dead"}"#).contains("invalid digit"));
    assert!(read(r#"{"name":"part.1","algorithm":"highwayhash256S","hash":"zz"}"#).contains("Invalid character"));
    assert!(read("not json").contains("expected"));
    assert_eq!(read(r#"{"name":"part.1","algorithm":"unknown","hash":"dead"}"#), StorageError::BitrotHashAlgoInvalid.to_string());
    let error = serde_json::from_str::<ChecksumInfo>(r#"{"name":"part.1","algorithm":"unknown","hash":"dead"}"#).unwrap_err();
    assert!(error.to_string().contains(&StorageError::BitrotHashAlgoInvalid.to_string()), "{error}");
}

#[test]
fn the_validity_of_a_first_format_object_depends_on_its_version_format_and_erasure_counts() {
    assert!(is_xl_meta_format_valid("1.0.1", "xl") && is_xl_meta_format_valid("1.0.0", "xl"));
    assert!(!is_xl_meta_format_valid("1.0.2", "xl") && !is_xl_meta_format_valid("1.0.1", "fs"));
    assert!(is_xl_meta_erasure_info_valid(2, 2) && is_xl_meta_erasure_info_valid(4, 0));
    assert!(!is_xl_meta_erasure_info_valid(1, 2) && !is_xl_meta_erasure_info_valid(0, 0));
}

#[test]
fn the_older_object_is_read_from_its_json_with_missing_keys_as_zero() {
    let object: XlMetaV1Object = serde_json::from_str(r#"{"version":"1.0.1","format":"xl","erasure":{"data":2,"parity":2,"distribution":[1,2,3,4]},"stat":{"size":7,"modTime":"2020-01-02T03:04:05Z"}}"#).unwrap();
    assert!(object.valid());
    assert_eq!(object.stat.size, 7);
    assert_eq!(object.stat.mod_time, Timestamp::from_secs_nanos(1_577_934_245, 0));
    assert!(object.meta.is_none() && object.parts.is_empty() && object.erasure.checksums.is_empty());
    let json = serde_json::to_value(&object).unwrap();
    assert!(json.get("meta").is_none() && json.get("parts").is_none() && json.get("versionId").is_none(), "empty values are not written");
}

#[test]
fn the_indexes_of_a_file_written_with_the_upstream_prefix_are_repaired_as_well() {
    let mut meta = XlMetaV2::with_prefix(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::Upstream);
    meta.insert_version(compressed_object(WINDOW, &[1 << 20, 1 << 20], vec![vec![1], vec![2]])).unwrap();
    let needle = b"\xbcX-Minio-Internal-compression";
    assert!(meta.versions[0].meta.windows(needle.len()).any(|window| window == needle), "stored with the upstream prefix");
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&meta), 2)).unwrap();
    assert!(stored_version(&loaded, 0).object_v2.unwrap().part_indices.is_empty());
}

#[test]
fn indexes_that_are_fewer_than_the_parts_are_cleared_as_far_as_they_go() {
    assert!(indexes_after_load(compressed_object(WINDOW, &[1 << 20, 1 << 20], vec![vec![1]]), 2).is_empty());
    assert_eq!(indexes_after_load(compressed_object(WINDOW, &[1 << 20, 9 << 20], vec![vec![1], vec![2]]), 2), [vec![], vec![2u8]]);
}

#[test]
fn a_version_header_that_is_decoded_again_loses_the_state_of_the_first_decode_in_every_field() {
    let mut reused = XlMetaV2Version::default();
    let first = XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(XlMetaV2Object { part_indices: msgp::Nilable::new(vec![vec![1]]), ..Default::default() })), ..Default::default() };
    reused.unmarshal_v(XL_META_VERSION, &first.encode_msg(Vec::new())).unwrap();
    let second = XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(XlMetaV2Object::default())), ..Default::default() };
    reused.unmarshal_v(XL_META_VERSION, &second.encode_msg(Vec::new())).unwrap();
    assert!(reused.object_v2.as_ref().unwrap().part_indices.is_empty());
    reused.unmarshal_v(XL_META_VERSION, &second.encode_msg(Vec::new())).unwrap();
    assert!(reused.object_v2.as_ref().unwrap().part_indices.is_empty(), "nothing to clear");
}

#[test]
fn a_checksum_of_json_that_is_not_one_is_refused() {
    assert!(serde_json::from_str::<ChecksumInfo>("{}").is_err());
    assert!(serde_json::from_str::<ChecksumInfo>("[1]").is_err());
}

#[test]
fn a_marker_type_with_no_marker_is_left_alone_by_the_timestamp_repair() {
    let hollow = XlMetaV2Version { type_: DELETE_TYPE, ..Default::default() };
    let mut decoded = XlMetaV2Version::default();
    decoded.unmarshal_v(1, &hollow.encode_msg(Vec::new())).unwrap();
    assert!(decoded.delete_marker.is_none());
}

#[test]
fn a_compressed_object_that_has_no_index_field_is_left_alone() {
    let mut version = compressed_object(WINDOW, &[1 << 20], Vec::new());
    version.object_v2.as_mut().unwrap().part_indices = msgp::Nilable::nil();
    assert!(indexes_after_load(version, 2).is_empty());
}

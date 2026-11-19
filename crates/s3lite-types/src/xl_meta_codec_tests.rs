//! The msgp codecs of the xl.meta types: every codec encodes, decodes to the same bytes, leaves what follows its value,
//! rejects every strict prefix of its encoding, and the map codecs skip fields they do not know.
use crate::cmd::*;
use crate::codec_check_tests::codec;
use crate::xl_meta_fixtures_tests::*;
use indexmap::IndexMap;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn sys(entries: &[(&str, &[u8])]) -> msgp::Nilable<IndexMap<String, Vec<u8>>> {
    msgp::Nilable::new(entries.iter().map(|(name, value)| (name.to_string(), value.to_vec())).collect())
}

fn full_object() -> XlMetaV2Object {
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
        mod_time: 1_000,
        meta_sys: sys(&[("k", b"v"), ("n", b"")]),
        meta_user: msgp::Nilable::new(IndexMap::from([("content-type".to_string(), "text/plain".to_string())])),
    }
}

fn nil_object() -> XlMetaV2Object {
    XlMetaV2Object {
        part_e_tags: msgp::Nilable::nil(),
        part_actual_sizes: msgp::Nilable::nil(),
        part_indices: msgp::Nilable::nil(),
        meta_sys: msgp::Nilable::nil(),
        meta_user: msgp::Nilable::nil(),
        ..full_object()
    }
}

fn marker_of(meta_sys: msgp::Nilable<IndexMap<String, Vec<u8>>>) -> XlMetaV2DeleteMarker {
    XlMetaV2DeleteMarker { version_id: version_bytes(MARKER_VERSION), mod_time: 2_000, meta_sys }
}

fn legacy() -> XlMetaV1Object {
    XlMetaV1Object {
        version: "1.0.1".into(),
        format: "xl".into(),
        stat: StatInfo { size: 10, mod_time: Timestamp::from_secs_nanos(500, 7), name: "object".into(), dir: true, mode: 0o644 },
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            checksums: vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: vec![1, 2] }],
        },
        srv: XlMetaV1ObjectSrv { release: "release".into() },
        meta: Some(HashMap::from([("etag".to_string(), "e".to_string())])),
        parts: vec![part_with_everything(), ObjectPartInfo { number: 2, size: 1, actual_size: 1, ..Default::default() }],
        version_id: "null".into(),
        data_dir: "legacy".into(),
    }
}

fn part_with_everything() -> ObjectPartInfo {
    ObjectPartInfo {
        e_tag: "etag".into(),
        number: 1,
        size: 9,
        actual_size: 9,
        mod_time: Timestamp::from_secs_nanos(400, 3),
        index: vec![5],
        checksums: Some(HashMap::from([("CRC32".to_string(), "abc".to_string())])),
        error: "failed".into(),
    }
}

codec!(object_with_every_field, XlMetaV2Object, full_object());
codec!(object_with_every_optional_field_nil, XlMetaV2Object, nil_object());
codec!(delete_marker_with_system_metadata, XlMetaV2DeleteMarker, marker_of(sys(&[("k", b"v")])));
codec!(delete_marker_without_system_metadata, XlMetaV2DeleteMarker, marker_of(msgp::Nilable::nil()));
codec!(version_of_an_object, XlMetaV2Version, XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(full_object())), written_by_version: 9, ..Default::default() });
codec!(version_of_a_marker, XlMetaV2Version, XlMetaV2Version { type_: DELETE_TYPE, delete_marker: Some(Box::new(marker_of(sys(&[("k", b"v")])))), ..Default::default() });
codec!(version_of_a_legacy_object, XlMetaV2Version, XlMetaV2Version { type_: LEGACY_TYPE, object_v1: Some(Box::new(legacy())), ..Default::default() });
codec!(version_that_holds_nothing, XlMetaV2Version, XlMetaV2Version::default());
codec!(version_with_all_three, XlMetaV2Version, XlMetaV2Version {
    type_: OBJECT_TYPE,
    object_v1: Some(Box::new(legacy())),
    object_v2: Some(Box::new(nil_object())),
    delete_marker: Some(Box::new(marker_of(msgp::Nilable::nil()))),
    written_by_version: 3,
});
codec!(version_header, XlMetaV2VersionHeader, XlMetaV2VersionHeader {
    version_id: version_bytes(FIRST_VERSION),
    mod_time: 77,
    signature: [1, 2, 3, 4],
    type_: OBJECT_TYPE,
    flags: XL_FLAG_INLINE_DATA,
    ec_n: 2,
    ec_m: 4,
});
codec!(legacy_object, XlMetaV1Object, legacy());
codec!(legacy_object_with_no_optional_part_fields, XlMetaV1Object, XlMetaV1Object { parts: vec![ObjectPartInfo::default()], meta: None, ..legacy() });
codec!(legacy_part_with_everything, ObjectPartInfo, part_with_everything());
codec!(legacy_part_with_nothing_optional, ObjectPartInfo, ObjectPartInfo { number: 1, ..Default::default() });
codec!(legacy_part_with_an_index_only, ObjectPartInfo, ObjectPartInfo { index: vec![1], ..Default::default() });
codec!(legacy_part_with_checksums_only, ObjectPartInfo, ObjectPartInfo { checksums: Some(HashMap::new()), ..Default::default() });
codec!(legacy_part_with_an_error_only, ObjectPartInfo, ObjectPartInfo { error: "e".into(), ..Default::default() });
codec!(legacy_erasure_info, ErasureInfo, legacy().erasure);
codec!(legacy_erasure_info_without_checksums, ErasureInfo, ErasureInfo { checksums: Vec::new(), ..legacy().erasure });
codec!(legacy_checksum, ChecksumInfo, ChecksumInfo { part_number: 4, algorithm: HIGHWAY_HASH256_S, hash: vec![9; 32] });
codec!(legacy_stat, StatInfo, legacy().stat);

#[test]
fn a_version_may_carry_explicit_nils_for_the_entries_it_does_not_hold() {
    let mut bytes = msgp::append_map_header(Vec::new(), 5);
    bytes = msgp::append_string(bytes, "Type");
    bytes = msgp::append_uint8(bytes, OBJECT_TYPE.0);
    for name in ["V1Obj", "V2Obj", "DelObj"] {
        bytes = msgp::append_string(bytes, name);
        bytes = msgp::append_nil(bytes);
    }
    bytes = msgp::append_string(bytes, "v");
    bytes = msgp::append_uint64(bytes, 5);
    // The decoder is used again for a version that held something: the nils clear it.
    let mut version = XlMetaV2Version {
        type_: LEGACY_TYPE,
        object_v1: Some(Box::default()),
        object_v2: Some(Box::default()),
        delete_marker: Some(Box::default()),
        written_by_version: 1,
    };
    assert!(version.unmarshal_msg(&bytes).unwrap().is_empty());
    assert!(version.object_v1.is_none() && version.object_v2.is_none() && version.delete_marker.is_none());
    assert_eq!((version.type_, version.written_by_version), (OBJECT_TYPE, 5));
    // Cut anywhere, it is refused.
    for length in 0..bytes.len() {
        assert!(XlMetaV2Version::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} bytes");
    }
}

#[test]
fn a_version_without_a_field_that_it_could_have_holds_none_after_the_decode() {
    let mut full = XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(full_object())), ..Default::default() };
    let only_type = XlMetaV2Version { type_: DELETE_TYPE, ..Default::default() }.encode_msg(Vec::new());
    full.unmarshal_msg(&only_type).unwrap();
    assert!(full.object_v2.is_none() && full.object_v1.is_none() && full.delete_marker.is_none());
    assert_eq!(full.type_, DELETE_TYPE);
}

#[test]
fn a_legacy_object_skips_the_fields_of_its_nested_maps_that_it_does_not_know() {
    let mut legacy = legacy();
    legacy.srv.release = "r".into();
    let bytes = legacy.encode_msg(Vec::new());
    let marker: &[u8] = b"\xa5Minio\x81\xa7Release\xa1r";
    let at = bytes.windows(marker.len()).position(|window| window == marker).unwrap();
    let mut extended = bytes[..at].to_vec();
    extended.extend_from_slice(b"\xa5Minio\x82\xa7Release\xa1r\xa2zz\x01");
    extended.extend_from_slice(&bytes[at + marker.len()..]);
    let mut decoded = XlMetaV1Object::default();
    assert!(decoded.unmarshal_msg(&extended).unwrap().is_empty());
    assert_eq!(decoded.srv.release, "r");
    assert_eq!(decoded.encode_msg(Vec::new()), bytes);
}

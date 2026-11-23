//! The msgp codecs of the xl.meta types: every codec encodes, decodes to the same bytes, leaves what follows its value,
//! rejects every strict prefix of its encoding, and the map codecs skip fields they do not know.
use anyhow::anyhow;
use crate::cmd::xl_storage_format_v1::{
    ChecksumInfo, ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object, XlMetaV1ObjectSrv,
};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, HIGHWAY_HASH, LEGACY_TYPE, OBJECT_TYPE, REED_SOLOMON, XL_FLAG_INLINE_DATA,
    XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2Version, XlMetaV2VersionHeader,
};
use crate::reloc::erasure::HIGHWAY_HASH256_S;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::codec_check_tests::{check_codec, Encoded};
use crate::xl_meta_fixtures_tests::{FIRST_DIR, FIRST_VERSION, MARKER_VERSION, legacy_object, marker, version_bytes};
use indexmap::IndexMap;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::collections::HashMap;

/// For a map codec: every field of the encoding cut anywhere, a key that is not text and an unknown field with a cut value are
/// refused, however deep the decoder is in the field when it fails.
fn check_field_cuts<T: Default>(name: &str, bytes: &[u8], unmarshal: impl for<'a> Fn(&mut T, &'a [u8]) -> anyhow::Result<&'a [u8]>) {
    let (count, mut rest) = msgp::read_map_header_bytes(bytes).unwrap();
    for _ in 0..count {
        let (field, after_key) = msgp::read_map_key_zc(rest).unwrap();
        let key_bytes = &rest[..rest.len() - after_key.len()];
        let after_value = msgp::skip(after_key).unwrap();
        let value = &after_key[..after_key.len() - after_value.len()];
        for cut in 0..value.len() {
            let mut crafted = msgp::append_map_header(Vec::new(), 1);
            crafted.extend_from_slice(key_bytes);
            crafted.extend_from_slice(&value[..cut]);
            assert!(unmarshal(&mut T::default(), &crafted).is_err(), "{name}: the field {} cut after {cut} bytes", String::from_utf8_lossy(field));
        }
        rest = after_value;
    }
    let mut number_as_key = msgp::append_map_header(Vec::new(), 1);
    number_as_key.extend_from_slice(&[1, 1]);
    assert!(unmarshal(&mut T::default(), &number_as_key).is_err(), "{name}: a key that is no text");
    let mut cut_unknown = msgp::append_map_header(Vec::new(), 1);
    cut_unknown = msgp::append_string(cut_unknown, "zz");
    cut_unknown.push(0xde);
    assert!(unmarshal(&mut T::default(), &cut_unknown).is_err(), "{name}: an unknown field with a cut value");
}

/// The codec test of a type that is a msgp map.
macro_rules! codec {
    ($test:ident, $type:ty, $sample:expr) => {
        #[test]
        fn $test() {
            let sample: $type = $sample;
            check_codec(
                stringify!($type),
                &sample,
                |value: &$type, bytes| value.marshal_msg(bytes).into_result(),
                |value: &mut $type, bytes| value.unmarshal_msg(bytes),
            );
            let bytes = sample.marshal_msg(Vec::new()).into_result().unwrap();
            if bytes[0] & 0xf0 == 0x80 || bytes[0] == 0xde {
                check_field_cuts::<$type>(stringify!($type), &bytes, |value, bytes| value.unmarshal_msg(bytes));
            }
        }
    };
}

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
        erasure_index: 300,
        erasure_dist: vec![200, 201, 202, 203],
        bitrot_checksum_algo: HIGHWAY_HASH,
        part_numbers: vec![300, 301],
        part_e_tags: msgp::Nilable::new(vec!["etag-of-the-first-part-with-some-length".to_string(), "etag-of-the-second-part".to_string()]),
        part_sizes: vec![70_000, 70_001],
        part_actual_sizes: msgp::Nilable::new(vec![70_000, 70_001]),
        part_indices: msgp::Nilable::new(vec![vec![7, 8, 9], Vec::new()]),
        size: 140_001,
        mod_time: 1 << 40,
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
        version: "1.0.1-with-more-text".into(),
        format: "xl".into(),
        stat: StatInfo { size: 70_000, mod_time: Timestamp::from_secs_nanos(500, 7), name: "object".into(), dir: true, mode: 0o644 },
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 200,
            parity_blocks: 100,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![200, 201, 202, 203],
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
        e_tag: "etag-of-the-part-with-some-length".into(),
        number: 300,
        size: 70_000,
        actual_size: 70_001,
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

#[test]
fn a_legacy_object_refuses_a_cut_inside_its_nested_map() {
    let mut legacy = legacy();
    legacy.srv.release = "r".into();
    let bytes = legacy.encode_msg(Vec::new());
    let marker: &[u8] = b"\xa5Minio\x81\xa7Release\xa1r";
    let at = bytes.windows(marker.len()).position(|window| window == marker).unwrap();
    let mut extended = bytes[..at].to_vec();
    extended.extend_from_slice(b"\xa5Minio\x82\xa7Release\xa1r\xa2zz\xde");
    extended.extend_from_slice(&bytes[at + marker.len()..]);
    assert!(XlMetaV1Object::default().unmarshal_msg(&extended).is_err());
    // A key that is no text in the nested map.
    let mut no_key = bytes[..at].to_vec();
    no_key.extend_from_slice(b"\xa5Minio\x81\x01\x01");
    no_key.extend_from_slice(&bytes[at + marker.len()..]);
    assert!(XlMetaV1Object::default().unmarshal_msg(&no_key).is_err());
}

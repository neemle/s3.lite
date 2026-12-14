use s3lite_msgp as msgp;
use s3lite_types::cmd::ObjectPartInfo;
use s3lite_types::cmd::{DELETE_TYPE, HIGHWAY_HASH, OBJECT_TYPE, REED_SOLOMON, XL_FLAG_FREE_VERSION, XL_META_VERSION, XlMetaV2, XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2Version, XlMetaV2VersionHeader};
use crate::stored_constants::{XL_HEADER_VERSION};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, encoded, key, object, stored_version, version_bytes,
    with_meta_version,
};
use indexmap::IndexMap;
use crate::xl_meta_formats_tests::constants::{SECOND, WINDOW};

fn sample_header() -> XlMetaV2VersionHeader {
    XlMetaV2VersionHeader {
        version_id: version_bytes(FIRST_VERSION),
        mod_time: 5 * SECOND,
        signature: [1, 2, 3, 4],
        type_: DELETE_TYPE,
        flags: XL_FLAG_FREE_VERSION,
        ec_n: 2,
        ec_m: 4,
    }
}

fn header_v2(header: &XlMetaV2VersionHeader) -> Vec<u8> {
    let mut bytes = msgp::append_array_header(Vec::new(), 5);
    bytes = msgp::append_bytes(bytes, &header.version_id);
    bytes = msgp::append_int64(bytes, header.mod_time);
    bytes = msgp::append_bytes(bytes, &header.signature);
    bytes = msgp::append_uint8(bytes, header.type_.0);
    msgp::append_uint8(bytes, header.flags.0)
}

fn header_v1(header: &XlMetaV2VersionHeader) -> Vec<u8> {
    let mut bytes = msgp::append_array_header(Vec::new(), 4);
    bytes = msgp::append_bytes(bytes, &header.version_id);
    bytes = msgp::append_int64(bytes, header.mod_time);
    bytes = msgp::append_uint8(bytes, header.type_.0);
    msgp::append_uint8(bytes, header.flags.0)
}

#[test]
fn a_version_header_of_each_format_version_decodes_what_that_version_stored() {
    let header = sample_header();
    let current = header.encode_msg(Vec::new());
    let mut decoded = XlMetaV2VersionHeader::default();
    assert!(decoded.unmarshal_v(XL_HEADER_VERSION, &current).unwrap().is_empty());
    assert_eq!(decoded, header);

    // Format 2 had no erasure layout and format 1 neither a signature: a header that was used before is reset.
    let mut reused = header;
    assert!(reused.unmarshal_v(2, &header_v2(&header)).unwrap().is_empty());
    assert_eq!(reused, XlMetaV2VersionHeader { ec_n: 0, ec_m: 0, ..header });
    let mut reused = header;
    assert!(reused.unmarshal_v(1, &header_v1(&header)).unwrap().is_empty());
    assert_eq!(reused, XlMetaV2VersionHeader { ec_n: 0, ec_m: 0, signature: [0; 4], ..header });

    let rest = [current.clone(), vec![0xc0]].concat();
    assert_eq!(XlMetaV2VersionHeader::default().unmarshal_v(XL_HEADER_VERSION, &rest).unwrap(), [0xc0]);
}

#[test]
fn a_version_header_of_an_unknown_format_version_is_refused() {
    let error = XlMetaV2VersionHeader::default().unmarshal_v(4, &sample_header().encode_msg(Vec::new())).unwrap_err();
    assert_eq!(error.to_string(), "unknown xlHeaderVersion: 4");
}

#[test]
fn a_cut_or_mismatching_version_header_is_an_error_in_every_format_version() {
    let header = sample_header();
    for (version, encoded) in [(1u8, header_v1(&header)), (2, header_v2(&header)), (XL_HEADER_VERSION, header.encode_msg(Vec::new()))] {
        for length in 0..encoded.len() {
            assert!(XlMetaV2VersionHeader::default().unmarshal_v(version, &encoded[..length]).is_err(), "format {version}, {length} bytes");
        }
    }
    // The array of another size.
    assert!(XlMetaV2VersionHeader::default().unmarshal_v(1, &header_v2(&header)).is_err());
    assert!(XlMetaV2VersionHeader::default().unmarshal_v(2, &header_v1(&header)).is_err());
    assert!(XlMetaV2VersionHeader::default().unmarshal_v(XL_HEADER_VERSION, &header_v2(&header)).is_err());
}

pub(super) fn marker_with(entries: &[(&str, &str)]) -> XlMetaV2Version {
    let sys: IndexMap<String, Vec<u8>> = entries.iter().map(|(name, value)| (name.to_string(), value.as_bytes().to_vec())).collect();
    XlMetaV2Version {
        type_: DELETE_TYPE,
        delete_marker: Some(Box::new(XlMetaV2DeleteMarker { version_id: version_bytes(MARKER_VERSION), mod_time: 3 * SECOND, meta_sys: msgp::Nilable::new(sys) })),
        ..Default::default()
    }
}

pub(super) fn sys_text(version: &XlMetaV2Version, name: &str) -> Option<String> {
    version.delete_marker.as_ref().unwrap().meta_sys.get(name).map(|value| String::from_utf8_lossy(value).to_string())
}

#[test]
fn the_replication_timestamps_of_a_marker_of_metadata_version_one_are_converted_to_utc() {
    let timestamp = key("replication-timestamp");
    let replica = key("replica-timestamp");
    let upstream = "x-older-internal-replication-timestamp";
    let stored = marker_with(&[(&timestamp, "2024-01-02T03:04:05+02:00"), (&replica, "2024-01-02T03:04:05.120+01:00"), ("other", "2024-01-02T03:04:05+02:00")]);
    let bytes = stored.encode_msg(Vec::new());

    let mut converted = XlMetaV2Version::default();
    converted.unmarshal_v(1, &bytes).unwrap();
    assert_eq!(sys_text(&converted, &timestamp).as_deref(), Some("2024-01-02T01:04:05Z"));
    assert_eq!(sys_text(&converted, &replica).as_deref(), Some("2024-01-02T02:04:05.12Z"), "the fraction has no trailing zeros");
    assert_eq!(sys_text(&converted, "other").as_deref(), Some("2024-01-02T03:04:05+02:00"), "only the two replication timestamps");

    let mut current = XlMetaV2Version::default();
    current.unmarshal_v(2, &bytes).unwrap();
    assert_eq!(sys_text(&current, &timestamp).as_deref(), Some("2024-01-02T03:04:05+02:00"), "metadata version 2 stores UTC already");

    // The upstream spelling is found, and a value that is no time stays.
    let upstream_marker = marker_with(&[(upstream, "2024-01-02T03:04:05+02:00"), (&replica, "yesterday")]);
    let mut converted = XlMetaV2Version::default();
    converted.unmarshal_v(0, &upstream_marker.encode_msg(Vec::new())).unwrap();
    assert_eq!(sys_text(&converted, &timestamp).as_deref(), Some("2024-01-02T01:04:05Z"), "read in the logical spelling");
    assert_eq!(sys_text(&converted, &replica).as_deref(), Some("yesterday"));

    // A marker without them, and a version that does not decode.
    let mut plain = XlMetaV2Version::default();
    plain.unmarshal_v(1, &marker_with(&[("other", "v")]).encode_msg(Vec::new())).unwrap();
    assert!(XlMetaV2Version::default().unmarshal_v(1, &bytes[..bytes.len() - 3]).is_err());
    let error = XlMetaV2Version::default().unmarshal_v(XL_META_VERSION + 1, &bytes).unwrap_err();
    assert_eq!(error.to_string(), "unknown xlMetaVersion: 4");
}

#[test]
fn a_decoded_object_has_no_empty_part_tags_and_does_not_keep_the_indexes_of_the_value_it_replaces() {
    let mut tagless = object(FIRST_VERSION, FIRST_DIR, 1_000);
    tagless.parts.push(ObjectPartInfo { number: 2, size: 5, actual_size: 5, ..Default::default() });
    let mut meta = XlMetaV2::default();
    meta.add_version(tagless).unwrap();
    let mut version = stored_version(&meta, 0);
    version.object_v2.as_mut().unwrap().part_e_tags = msgp::Nilable::new(vec![String::new(), String::new()]);
    let bytes = version.encode_msg(Vec::new());
    let mut decoded = XlMetaV2Version::default();
    decoded.unmarshal_v(XL_META_VERSION, &bytes).unwrap();
    assert!(decoded.object_v2.as_ref().unwrap().part_e_tags.is_nil(), "tags that are all empty are none");

    version.object_v2.as_mut().unwrap().part_e_tags = msgp::Nilable::new(vec!["t".to_string(), String::new()]);
    let mut decoded = XlMetaV2Version::default();
    decoded.unmarshal_v(XL_META_VERSION, &version.encode_msg(Vec::new())).unwrap();
    assert_eq!(decoded.object_v2.as_ref().unwrap().part_e_tags.len(), 2);

    // Decoding over a version that had indexes: the omitted field is cleared.
    let mut with_indexes = version.clone();
    with_indexes.object_v2.as_mut().unwrap().part_indices = msgp::Nilable::new(vec![vec![1], vec![2]]);
    let mut reused = XlMetaV2Version::default();
    reused.unmarshal_v(XL_META_VERSION, &with_indexes.encode_msg(Vec::new())).unwrap();
    assert_eq!(reused.object_v2.as_ref().unwrap().part_indices.len(), 2);
    reused.unmarshal_v(XL_META_VERSION, &version.encode_msg(Vec::new())).unwrap();
    assert!(reused.object_v2.as_ref().unwrap().part_indices.is_empty());
}

pub(super) fn compressed_object(written_by: u64, actual_sizes: &[i64], indexes: Vec<Vec<u8>>) -> XlMetaV2Version {
    let mut meta_sys = IndexMap::new();
    meta_sys.insert(format!("{RESERVED_METADATA_PREFIX}compression"), b"klauspost/compress/s2".to_vec());
    let parts = actual_sizes.len();
    XlMetaV2Version {
        type_: OBJECT_TYPE,
        written_by_version: written_by,
        object_v2: Some(Box::new(XlMetaV2Object {
            version_id: version_bytes(FIRST_VERSION),
            data_dir: version_bytes(FIRST_DIR),
            erasure_algorithm: REED_SOLOMON,
            erasure_m: 2,
            erasure_n: 2,
            erasure_block_size: 1 << 20,
            erasure_dist: vec![1, 2, 3, 4],
            bitrot_checksum_algo: HIGHWAY_HASH,
            part_numbers: (1..=parts).collect(),
            part_sizes: actual_sizes.to_vec(),
            part_actual_sizes: msgp::Nilable::new(actual_sizes.to_vec()),
            part_indices: msgp::Nilable::new(indexes),
            size: 10,
            mod_time: 1_000 * SECOND,
            meta_sys: msgp::Nilable::new(meta_sys),
            ..Default::default()
        })),
        ..Default::default()
    }
}

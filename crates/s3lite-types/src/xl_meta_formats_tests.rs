//! The older encodings of an xl.meta that are still read: the version headers of format versions 1 and 2, the version
//! entries of metadata version 1, the xl.json of the first format, and the repairs a load applies to files that older
//! releases wrote.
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
use crate::reloc::erasure::HIGHWAY_HASH256_S;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, encoded, key, object, stored_version, version_bytes,
    with_meta_version,
};
use indexmap::IndexMap;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

const SECOND: i64 = 1_000_000_000;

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

fn marker_with(entries: &[(&str, &str)]) -> XlMetaV2Version {
    let sys: IndexMap<String, Vec<u8>> = entries.iter().map(|(name, value)| (name.to_string(), value.as_bytes().to_vec())).collect();
    XlMetaV2Version {
        type_: DELETE_TYPE,
        delete_marker: Some(Box::new(XlMetaV2DeleteMarker { version_id: version_bytes(MARKER_VERSION), mod_time: 3 * SECOND, meta_sys: msgp::Nilable::new(sys) })),
        ..Default::default()
    }
}

fn sys_text(version: &XlMetaV2Version, name: &str) -> Option<String> {
    version.delete_marker.as_ref().unwrap().meta_sys.get(name).map(|value| String::from_utf8_lossy(value).to_string())
}

#[test]
fn the_replication_timestamps_of_a_marker_of_metadata_version_one_are_converted_to_utc() {
    let timestamp = key("replication-timestamp");
    let replica = key("replica-timestamp");
    let upstream = "x-minio-internal-replication-timestamp";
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

fn compressed_object(written_by: u64, actual_sizes: &[i64], indexes: Vec<Vec<u8>>) -> XlMetaV2Version {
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

/// The part indexes after loading a file of metadata version `meta_version` that holds `version`.
fn indexes_after_load(version: XlMetaV2Version, meta_version: u8) -> Vec<Vec<u8>> {
    let mut meta = XlMetaV2::default();
    meta.insert_version(version).unwrap();
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&meta), meta_version)).unwrap();
    let version = stored_version(&loaded, 0);
    version.object_v2.unwrap().part_indices.iter().cloned().collect()
}

/// A moment inside the window of the releases that wrote inconsistent compression indexes.
const WINDOW: u64 = 1_710_000_000;

#[test]
fn the_compression_indexes_written_by_the_releases_of_a_known_issue_are_cleared_when_loaded() {
    // Parts of 4 MiB and 9 MiB: the small one cannot have had an index.
    let sizes = [4 << 20, 9 << 20];
    let both = || vec![vec![1u8, 2], vec![3u8]];
    assert_eq!(indexes_after_load(compressed_object(WINDOW, &sizes, both()), 2), [vec![], vec![3u8]], "the small part loses its index");
    assert!(indexes_after_load(compressed_object(WINDOW, &[1 << 20, 2 << 20], both()), 2).is_empty(), "all of them empty: the field goes");
    assert!(indexes_after_load(compressed_object(WINDOW, &[1 << 20, 1 << 20], vec![vec![1], vec![]]), 1).is_empty());
    assert!(indexes_after_load(compressed_object(WINDOW, &[1 << 20], vec![vec![1], vec![2]]), 2).is_empty(), "more indexes than parts");
}

#[test]
fn compression_indexes_are_left_alone_outside_the_window_or_when_there_is_nothing_to_clear() {
    let sizes = [4 << 20, 9 << 20];
    let both = || vec![vec![1u8, 2], vec![3u8]];
    // Not in the window, or written by the current metadata version: left alone.
    for untouched in [compressed_object(1_600_000_000, &sizes, both()), compressed_object(1_800_000_000, &sizes, both())] {
        assert_eq!(indexes_after_load(untouched, 2), both());
    }
    assert_eq!(indexes_after_load(compressed_object(WINDOW, &sizes, both()), 3), both(), "metadata version 3 has the fix");
    assert_eq!(indexes_after_load(compressed_object(WINDOW, &[9 << 20, 9 << 20], both()), 2), both(), "big parts keep theirs");
    // No indexes to look at.
    assert!(indexes_after_load(compressed_object(WINDOW, &sizes, Vec::new()), 2).is_empty());
    let mut tagged = compressed_object(WINDOW, &sizes, both());
    tagged.object_v2.as_mut().unwrap().meta_sys.insert(format!("{RESERVED_METADATA_PREFIX}compression"), b"other".to_vec());
    assert_eq!(indexes_after_load(tagged, 2), both(), "only s2 compressed objects are candidates");
}

#[test]
fn a_version_that_does_not_decode_is_left_as_it_is_by_the_repairs() {
    let mut meta = XlMetaV2::default();
    meta.insert_version(compressed_object(WINDOW, &[1 << 20], vec![vec![1]])).unwrap();
    let candidate = b"\xa7PartIdx\xbdX-S3lite-Internal-compression\xc4\x15klauspost/compress/s2 and then garbage".to_vec();
    meta.versions[0].meta = candidate.clone();
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&meta), 2)).unwrap();
    assert_eq!(loaded.versions[0].meta, candidate);

    let mut damaged_marker = XlMetaV2::default();
    damaged_marker.insert_version(marker_with(&[(&key("replication-timestamp"), "2024-01-02T03:04:05+02:00")])).unwrap();
    damaged_marker.versions[0].meta = vec![0xc1];
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_meta_version(&encoded(&damaged_marker), 1)).unwrap();
    assert_eq!(loaded.versions[0].meta, vec![0xc1], "nothing could be rewritten");
}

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

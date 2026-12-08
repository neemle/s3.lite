use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use chrono::{TimeZone, Utc};
use indexmap::IndexMap;
use std::collections::HashMap;
use crate::constants::VECTORS;

fn vectors() -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(VECTORS).unwrap().as_object().unwrap().clone()
}

pub(super) fn vec_bytes(name: &str) -> Vec<u8> {
    hex::decode(vectors().get(name).unwrap_or_else(|| panic!("vector {name} missing")).as_str().unwrap()).unwrap()
}

fn uid(text: &str) -> [u8; 16] {
    let chars: String = text.chars().filter(|char| *char != '-').collect();
    hex::decode(chars).unwrap().try_into().unwrap()
}

pub(super) fn mt() -> Timestamp {
    Utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap().into()
}

fn mt_nanos() -> i64 {
    1_700_000_000i64 * 1_000_000_000 + 123_456_789
}

pub(super) fn first_diff(test_bytes: &[u8], base64_bytes: &[u8]) -> String {
    let n = test_bytes.iter().zip(base64_bytes.iter()).position(|(x, y)| x != y).unwrap_or(test_bytes.len().min(base64_bytes.len()));
    format!("len {} vs {}, first difference at {}: rust {} | go {}", test_bytes.len(), base64_bytes.len(), n, hex::encode(&test_bytes[n.saturating_sub(8)..(n + 24).min(test_bytes.len())]), hex::encode(&base64_bytes[n.saturating_sub(8)..(n + 24).min(base64_bytes.len())]))
}

pub(super) fn check_msgp_vector<T, E, M, U>(name: &str, built: T, marshal: M, unmarshal: U)
where
    T: Default,
    E: std::fmt::Debug + std::fmt::Display,
    M: Fn(&T, Vec<u8>) -> Result<Vec<u8>, E>,
    U: for<'a> Fn(&mut T, &'a [u8]) -> Result<&'a [u8], E>,
{
    let reference = vec_bytes(name);
    // 1. decode what the reference wrote, re-encode
    let mut dec = T::default();
    let rest = unmarshal(&mut dec, &reference).unwrap_or_else(|error| panic!("{}: decode of the reference bytes failed: {:#}", name, error));
    assert!(rest.is_empty(), "{}: {} trailing bytes after decode", name, rest.len());
    let again = marshal(&dec, Vec::new()).unwrap();
    assert_eq!(again, reference, "{}: decode->encode differs ({})", name, first_diff(&again, &reference));
    // 2. encode the same value built in Rust
    let mine = marshal(&built, Vec::new()).unwrap();
    assert_eq!(mine, reference, "{}: Rust-built value differs from the reference ({})", name, first_diff(&mine, &reference));
    eprintln!("  proven vs the reference bytes: {:<34} {} bytes", name, reference.len());
}

fn sys1(key: &str, payload: &[u8]) -> msgp::Nilable<IndexMap<String, Vec<u8>>> {
    msgp::Nilable::new(IndexMap::from([(key.to_string(), payload.to_vec())]))
}

fn obj_full() -> XlMetaV2Object {
    XlMetaV2Object {
        version_id: uid("11111111-2222-3333-4444-555555555555"),
        data_dir: uid("fedcba98-7654-3210-fedc-ba9876543210"),
        erasure_algorithm: REED_SOLOMON,
        erasure_m: 2,
        erasure_n: 2,
        erasure_block_size: 1048576,
        erasure_index: 3,
        erasure_dist: vec![3, 4, 1, 2],
        bitrot_checksum_algo: HIGHWAY_HASH,
        part_numbers: vec![1, 2, 3],
        part_e_tags: msgp::Nilable::new(vec!["e1".into(), "e2".into(), "e3".into()]),
        part_sizes: vec![5242880, 5242880, 1000],
        part_actual_sizes: msgp::Nilable::new(vec![5242880, 5242880, 1000]),
        part_indices: msgp::Nilable::new(vec![vec![1, 2], vec![], vec![3]]),
        size: 10486760,
        mod_time: mt_nanos(),
        meta_sys: sys1(&format!("{}Internal-actual-size", crate::vendor_fixture::expect("header_prefix_canonical")), b"10486760"),
        meta_user: msgp::Nilable::new(IndexMap::from([("content-type".to_string(), "application/octet-stream".to_string())])),
    }
}

pub(super) fn erasure_info() -> ErasureInfo {
    ErasureInfo {
        algorithm: "reedsolomon".into(),
        data_blocks: 2,
        parity_blocks: 2,
        block_size: 10485760,
        index: 1,
        distribution: vec![1, 2, 3, 4],
        checksums: vec![
            ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: vec![9, 8, 7] },
            ChecksumInfo { part_number: 2, algorithm: HIGHWAY_HASH256, hash: vec![] },
        ],
    }
}

fn stat_info() -> StatInfo {
    StatInfo { size: 1234, mod_time: mt(), name: "obj".into(), dir: false, mode: 0o644 }
}

fn check_version_header_vectors(vid1: [u8; 16], vid2: [u8; 16]) {
    msgp_vector!(
        "xlMetaV2VersionHeader",
        XlMetaV2VersionHeader,
        XlMetaV2VersionHeader { version_id: vid1, mod_time: mt_nanos(), signature: [1, 2, 3, 4], type_: OBJECT_TYPE, flags: XL_FLAG_USES_DATA_DIR | XL_FLAG_INLINE_DATA, ec_n: 2, ec_m: 2 }
    );
    msgp_vector!(
        "xlMetaV2VersionHeader_delete",
        XlMetaV2VersionHeader,
        XlMetaV2VersionHeader { version_id: vid2, mod_time: -5, signature: [0xff, 0, 0xaa, 0x55], type_: DELETE_TYPE, flags: XL_FLAG_FREE_VERSION, ec_n: 0, ec_m: 0 }
    );
}

fn check_delete_marker_vectors(vid2: [u8; 16]) {
    msgp_vector!(
        "xlMetaV2DeleteMarker",
        XlMetaV2DeleteMarker,
        XlMetaV2DeleteMarker { version_id: vid2, mod_time: mt_nanos(), meta_sys: sys1(&format!("{}Internal-replication-status", crate::vendor_fixture::expect("header_prefix_canonical")), b"COMPLETED") }
    );
    msgp_vector!("xlMetaV2DeleteMarker_nilmeta", XlMetaV2DeleteMarker, XlMetaV2DeleteMarker { version_id: vid2, mod_time: 42, meta_sys: msgp::Nilable::nil() });
    msgp_vector!("xlMetaV2DeleteMarker_emptymeta", XlMetaV2DeleteMarker, XlMetaV2DeleteMarker { version_id: vid2, mod_time: 42, meta_sys: msgp::Nilable::make() });
}

fn check_object_vectors() {
    msgp_vector!("xlMetaV2Object", XlMetaV2Object, obj_full());
    let mut xl_meta_v2_object = obj_full();
    xl_meta_v2_object.part_e_tags = msgp::Nilable::nil();
    xl_meta_v2_object.part_actual_sizes = msgp::Nilable::nil();
    xl_meta_v2_object.part_indices = msgp::Nilable::nil();
    xl_meta_v2_object.meta_sys = msgp::Nilable::nil();
    xl_meta_v2_object.meta_user = msgp::Nilable::nil();
    msgp_vector!("xlMetaV2Object_nils", XlMetaV2Object, xl_meta_v2_object.clone());
    xl_meta_v2_object.part_e_tags = msgp::Nilable::make();
    xl_meta_v2_object.part_actual_sizes = msgp::Nilable::make();
    xl_meta_v2_object.part_indices = msgp::Nilable::make();
    xl_meta_v2_object.meta_sys = msgp::Nilable::make();
    xl_meta_v2_object.meta_user = msgp::Nilable::make();
    msgp_vector!("xlMetaV2Object_empties", XlMetaV2Object, xl_meta_v2_object);
}

fn check_version_vectors(vid2: [u8; 16]) {
    msgp_vector!(
        "xlMetaV2Version_object",
        XlMetaV2Version,
        XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(obj_full())), written_by_version: 1700000000, ..Default::default() }
    );
    msgp_vector!(
        "xlMetaV2Version_delete",
        XlMetaV2Version,
        XlMetaV2Version {
            type_: DELETE_TYPE,
            delete_marker: Some(Box::new(XlMetaV2DeleteMarker { version_id: vid2, mod_time: 7, meta_sys: msgp::Nilable::nil() })),
            written_by_version: 1700000000,
            ..Default::default()
        }
    );
}

#[test]
fn reference_vectors_xl_meta_types() {
    crate::compat::install_compat();
    let vid1 = uid("11111111-2222-3333-4444-555555555555");
    let vid2 = uid("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");

    check_version_header_vectors(vid1, vid2);
    check_delete_marker_vectors(vid2);
    check_object_vectors();
    check_version_vectors(vid2);
}

fn check_erasure_checksum_stat_vectors() {
    msgp_vector!("ErasureInfo", ErasureInfo, erasure_info());
    msgp_vector!("ErasureInfo_empty", ErasureInfo, ErasureInfo::default());
    msgp_vector!("ChecksumInfo", ChecksumInfo, ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: vec![9, 8, 7] });
    msgp_vector!("StatInfo", StatInfo, stat_info());
}

fn check_object_part_info_vectors() {
    msgp_vector!(
        "ObjectPartInfo",
        ObjectPartInfo,
        ObjectPartInfo {
            e_tag: "etag-1".into(),
            number: 2,
            size: 100,
            actual_size: 90,
            mod_time: mt(),
            index: vec![0xde, 0xad],
            checksums: Some(HashMap::from([("CRC32C".to_string(), "AAAAAA==".to_string())])),
            error: "oops".into(),
        }
    );
    msgp_vector!("ObjectPartInfo_min", ObjectPartInfo, ObjectPartInfo { number: 1, size: 5, ..Default::default() });
}

fn xl_meta_v1_object_value() -> XlMetaV1Object {
    XlMetaV1Object {
        version: "1.0.2".into(),
        format: "xl".into(),
        stat: stat_info(),
        erasure: erasure_info(),
        srv: XlMetaV1ObjectSrv { release: "RELEASE.2020-01-01T00-00-00Z".into() },
        meta: Some(HashMap::from([("etag".to_string(), "abc".to_string())])),
        parts: vec![ObjectPartInfo { e_tag: "e".into(), number: 1, size: 5, actual_size: 5, mod_time: mt(), ..Default::default() }],
        version_id: String::new(),
        data_dir: "legacy".into(),
    }
}

#[test]
fn reference_vectors_legacy_v1_types() {
    crate::compat::install_compat();
    check_erasure_checksum_stat_vectors();
    check_object_part_info_vectors();
    msgp_vector!("xlMetaV1Object", XlMetaV1Object, xl_meta_v1_object_value());
}

pub(super) fn file_info_replication_state() -> ReplicationState {
    ReplicationState {
        replica_time_stamp: mt(),
        replica_status: s3lite_api::domain::bucket_rules::replication::StatusType("REPLICA".into()),
        delete_marker: true,
        replication_time_stamp: mt(),
        replication_status_internal: "arn1=COMPLETED;".into(),
        version_purge_status_internal: "arn1=PENDING;".into(),
        replicate_decision_str: "arn1=true;false;arn1;".into(),
        targets: HashMap::from([("arn1".to_string(), s3lite_api::domain::bucket_rules::replication::StatusType("COMPLETED".into()))]),
        purge_targets: HashMap::from([("arn1".to_string(), s3lite_api::domain::bucket_rules::replication::VersionPurgeStatusType("PENDING".into()))]),
        reset_statuses_map: HashMap::from([("arn1".to_string(), "reset-id".to_string())]),
    }
}

/// The trailing fields of the FileInfo vector (inline data, counters, checksum); the rest comes from `file_info`.
pub(super) fn file_info_trailer() -> FileInfo {
    FileInfo {
        data: Some(b"inline-data".to_vec()),
        num_versions: 3,
        successor_mod_time: mt(),
        fresh: true,
        idx: 5,
        checksum: Some(vec![1, 2, 3]),
        versioned: true,
        ..Default::default()
    }
}

//! Byte vectors captured from the real Go implementation (DOS-83 oracle). The vectors in
//! tests/fixtures/go_oracle/go_vectors.json are produced by scripts/gen_go_oracle.sh, which runs a scratch Go test
//! (scripts/go_oracle/go/zz_oracle_vectors_test.go, compiled into package cmd of go-src via `go test -overlay`) that
//! msgp-encodes fixed populated values. Every vector is checked twice:
//!   * decode(Go bytes) -> encode must give the same bytes (the decoder accepts what Go writes and the encoder is canonical);
//!   * the same value built in Rust must encode to exactly the Go bytes (the encoder is what Go would write).
//! Maps in the vectors have at most one entry because Go map iteration (and therefore msgp output) is unordered.
use s3lite_time::Timestamp;
use chrono::{TimeZone, Utc};
use indexmap::IndexMap;
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_msgp as msgp;
use std::collections::HashMap;

const VECTORS: &str = include_str!("fixtures/go_oracle/go_vectors.json");

fn vectors() -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(VECTORS).unwrap().as_object().unwrap().clone()
}

fn vec_bytes(name: &str) -> Vec<u8> {
    hex::decode(vectors().get(name).unwrap_or_else(|| panic!("vector {name} missing")).as_str().unwrap()).unwrap()
}

fn uid(text: &str) -> [u8; 16] {
    let chars: String = text.chars().filter(|char| *char != '-').collect();
    hex::decode(chars).unwrap().try_into().unwrap()
}

fn mt() -> Timestamp {
    Utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap().into()
}

fn mt_nanos() -> i64 {
    1_700_000_000i64 * 1_000_000_000 + 123_456_789
}

fn first_diff(test_bytes: &[u8], go_bytes: &[u8]) -> String {
    let n = test_bytes.iter().zip(go_bytes.iter()).position(|(x, y)| x != y).unwrap_or(test_bytes.len().min(go_bytes.len()));
    format!("len {} vs {}, first difference at {}: rust {} | go {}", test_bytes.len(), go_bytes.len(), n, hex::encode(&test_bytes[n.saturating_sub(8)..(n + 24).min(test_bytes.len())]), hex::encode(&go_bytes[n.saturating_sub(8)..(n + 24).min(go_bytes.len())]))
}

fn check_msgp_vector<T, E, M, U>(name: &str, built: T, marshal: M, unmarshal: U)
where
    T: Default,
    E: std::fmt::Debug + std::fmt::Display,
    M: Fn(&T, Vec<u8>) -> Result<Vec<u8>, E>,
    U: for<'a> Fn(&mut T, &'a [u8]) -> Result<&'a [u8], E>,
{
    let go = vec_bytes(name);
    // 1. decode what Go wrote, re-encode
    let mut dec = T::default();
    let rest = unmarshal(&mut dec, &go).unwrap_or_else(|error| panic!("{}: decode of Go bytes failed: {:#}", name, error));
    assert!(rest.is_empty(), "{}: {} trailing bytes after decode", name, rest.len());
    let again = marshal(&dec, Vec::new()).unwrap();
    assert_eq!(again, go, "{}: decode->encode differs ({})", name, first_diff(&again, &go));
    // 2. encode the same value built in Rust
    let mine = marshal(&built, Vec::new()).unwrap();
    assert_eq!(mine, go, "{}: Rust-built value differs from Go ({})", name, first_diff(&mine, &go));
    eprintln!("  proven vs Go bytes: {:<34} {} bytes", name, go.len());
}

macro_rules! msgp_vector {
    ($name:expr_2021, $t:ty, $value:expr_2021) => {
        check_msgp_vector::<$t, _, _, _>($name, $value, <$t>::marshal_msg, <$t>::unmarshal_msg)
    };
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
        meta_sys: sys1("X-Minio-Internal-actual-size", b"10486760"),
        meta_user: msgp::Nilable::new(IndexMap::from([("content-type".to_string(), "application/octet-stream".to_string())])),
    }
}

fn erasure_info() -> ErasureInfo {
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
        XlMetaV2DeleteMarker { version_id: vid2, mod_time: mt_nanos(), meta_sys: sys1("X-Minio-Internal-replication-status", b"COMPLETED") }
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
fn go_vectors_xl_meta_types() {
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
fn go_vectors_legacy_v1_types() {
    check_erasure_checksum_stat_vectors();
    check_object_part_info_vectors();
    msgp_vector!("xlMetaV1Object", XlMetaV1Object, xl_meta_v1_object_value());
}

fn file_info_replication_state() -> ReplicationState {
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
fn file_info_trailer() -> FileInfo {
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

fn file_info() -> FileInfo {
    FileInfo {
        volume: "bucket".into(),
        name: "dir/obj".into(),
        version_id: "11111111-2222-3333-4444-555555555555".into(),
        is_latest: true,
        deleted: false,
        transition_status: "complete".into(),
        transitioned_obj_name: "tobj".into(),
        transition_tier: "TIER".into(),
        transition_version_id: "tv1".into(),
        expire_restored: true,
        data_dir: "fedcba98-7654-3210-fedc-ba9876543210".into(),
        xlv1: false,
        mod_time: mt(),
        size: 12345,
        mode: 0o644,
        written_by_version: 1700000000,
        metadata: HashMap::from([("etag".to_string(), "d41d8cd98f00b204e9800998ecf8427e".to_string())]),
        parts: vec![ObjectPartInfo { e_tag: "e1".into(), number: 1, size: 100, actual_size: 100, mod_time: mt(), ..Default::default() }],
        erasure: erasure_info(),
        mark_deleted: true,
        replication_state: file_info_replication_state(),
        ..file_info_trailer()
    }
}

fn check_file_info_vectors() {
    msgp_vector!("FileInfo", FileInfo, file_info());
    // The zero FileInfo: Go time.Time{} is year 1 and so is the default Time; decode must give back Go's bytes.
    let go = vec_bytes("FileInfo_empty");
    let mut dec = FileInfo::default();
    assert!(dec.unmarshal_msg(&go).unwrap().is_empty());
    let again = dec.marshal_msg(Vec::new()).unwrap();
    assert_eq!(again, go, "FileInfo_empty: {}", first_diff(&again, &go));
}

fn time_at(offset_secs: i64) -> Timestamp {
    mt() + chrono::Duration::seconds(offset_secs)
}

/// The byte configs of the fully populated BucketMetadata vector (the update times are set by the caller).
fn bucket_metadata_configs() -> BucketMetadata {
    BucketMetadata {
        name: "bucket".into(),
        created: mt(),
        lock_enabled: true,
        policy_config_json: br#"{"Version":"2012-10-17"}"#.to_vec(),
        notification_config_xml: b"<n/>".to_vec(),
        lifecycle_config_xml: b"<l/>".to_vec(),
        object_lock_config_xml: b"<o/>".to_vec(),
        versioning_config_xml: b"<v/>".to_vec(),
        encryption_config_xml: b"<e/>".to_vec(),
        tagging_config_xml: b"<t/>".to_vec(),
        quota_config_json: br#"{"quota":1}"#.to_vec(),
        replication_config_xml: b"<r/>".to_vec(),
        bucket_targets_config_json: b"[]".to_vec(),
        bucket_targets_config_meta_json: b"{}".to_vec(),
        cors_config_xml: b"<c/>".to_vec(),
        ..Default::default()
    }
}

fn bucket_metadata_full() -> BucketMetadata {
    BucketMetadata {
        policy_config_updated_at: mt(),
        object_lock_config_updated_at: time_at(1),
        encryption_config_updated_at: time_at(2),
        tagging_config_updated_at: time_at(3),
        quota_config_updated_at: time_at(4),
        replication_config_updated_at: time_at(5),
        versioning_config_updated_at: time_at(6),
        lifecycle_config_updated_at: time_at(7),
        notification_config_updated_at: time_at(8),
        bucket_targets_config_updated_at: time_at(9),
        bucket_targets_config_meta_updated_at: time_at(10),
        cors_config_updated_at: time_at(11),
        ..bucket_metadata_configs()
    }
}

fn check_bucket_metadata_vectors() {
    msgp_vector!("BucketMetadata", BucketMetadata, bucket_metadata_full());
    let go = vec_bytes("BucketMetadata_min");
    let mut dec = BucketMetadata::default();
    assert!(dec.unmarshal_msg(&go).unwrap().is_empty());
    assert_eq!(dec.name, "b2");
    let again = dec.marshal_msg(Vec::new()).unwrap();
    assert_eq!(again, go, "BucketMetadata_min: {}", first_diff(&again, &go));
}

fn pool_decommission_info() -> PoolDecommissionInfo {
    PoolDecommissionInfo {
        start_time: mt(),
        start_size: 100,
        total_size: 1000,
        current_size: 900,
        complete: false,
        failed: true,
        canceled: false,
        queued_buckets: vec!["a".into(), "b".into()],
        decommissioned_buckets: vec!["c".into()],
        bucket: "a".into(),
        prefix: "p/".into(),
        object: "o".into(),
        items_decommissioned: 5,
        items_decommission_failed: 1,
        bytes_done: 50,
        bytes_failed: 2,
    }
}

fn pool_meta_value() -> PoolMeta {
    PoolMeta {
        version: 1,
        pools: vec![
            PoolStatus { id: 0, cmd_line: "/data/d{1...4}".into(), last_update: mt(), decommission: Some(pool_decommission_info()) },
            PoolStatus { id: 1, cmd_line: "/data2".into(), last_update: mt(), decommission: None },
        ],
        dont_save: false,
    }
}

#[test]
fn go_vectors_file_info_bucket_metadata_pool_meta() {
    check_file_info_vectors();
    check_bucket_metadata_vectors();
    msgp_vector!("poolMeta", PoolMeta, pool_meta_value());
}

// The xl.meta stems live in s3lite-types: the writer carries the version stamp the drive would give it.
fn stamped() -> XlMetaV2 {
    XlMetaV2::with_settings(XlMetaSettings { version_unix: 1_700_000_000, ..Default::default() })
}

const CONTAINER_VID1: &str = "11111111-2222-3333-4444-555555555555";
const CONTAINER_VID2: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
const CONTAINER_VID3: &str = "01234567-89ab-cdef-0123-456789abcdef";
const CONTAINER_DD1: &str = "fedcba98-7654-3210-fedc-ba9876543210";
const CONTAINER_DD2: &str = "0f0e0d0c-0b0a-0908-0706-050403020100";
const HELLO: &[u8] = b"hello world";
const ETAG1: (&str, &str) = ("etag", "5eb63bbbe01eeed093cb22bb8f5acdc3");

/// The arguments of one FileInfo of the container vectors.
struct FileInfoSpec<'a> {
    version_id: &'a str,
    data_dir: &'a str,
    size: i64,
    mod_time: Timestamp,
    data: Option<&'a [u8]>,
    parts: Vec<ObjectPartInfo>,
    meta: (&'a str, &'a str),
}

impl FileInfoSpec<'_> {
    fn build(self) -> FileInfo {
        FileInfo {
            volume: "bucket".into(),
            name: "obj".into(),
            version_id: if self.version_id == "null" { String::new() } else { self.version_id.into() },
            data_dir: self.data_dir.into(),
            mod_time: self.mod_time,
            size: self.size,
            metadata: HashMap::from([(self.meta.0.to_string(), self.meta.1.to_string())]),
            parts: self.parts,
            data: self.data.map(<[u8]>::to_vec),
            erasure: ErasureInfo { algorithm: "ReedSolomon".into(), data_blocks: 2, parity_blocks: 2, block_size: 1048576, index: 1, distribution: vec![1, 2, 3, 4], checksums: vec![] },
            ..Default::default()
        }
    }
}

fn single_part() -> Vec<ObjectPartInfo> {
    vec![ObjectPartInfo { e_tag: String::new(), number: 1, size: 11, actual_size: 11, ..Default::default() }]
}

fn three_parts() -> Vec<ObjectPartInfo> {
    vec![
        ObjectPartInfo { e_tag: "a".into(), number: 1, size: 5242880, actual_size: 5242880, ..Default::default() },
        ObjectPartInfo { e_tag: "b".into(), number: 2, size: 5242880, actual_size: 5242880, ..Default::default() },
        ObjectPartInfo { e_tag: "c".into(), number: 3, size: 10, actual_size: 10, ..Default::default() },
    ]
}

/// An inline single-part version of 11 bytes ("hello world") under the first data dir.
fn inline_file_info(version_id: &str, meta: (&str, &str)) -> FileInfo {
    FileInfoSpec { version_id, data_dir: CONTAINER_DD1, size: 11, mod_time: mt(), data: Some(HELLO), parts: single_part(), meta }.build()
}

fn three_part_file_info() -> FileInfo {
    FileInfoSpec {
        version_id: CONTAINER_VID3,
        data_dir: CONTAINER_DD2,
        size: 10485770,
        mod_time: mt() + chrono::Duration::seconds(1),
        data: None,
        parts: three_parts(),
        meta: ("etag", "deadbeef-3"),
    }
    .build()
}

fn delete_marker_file_info() -> FileInfo {
    FileInfo { volume: "bucket".into(), name: "obj".into(), version_id: CONTAINER_VID2.into(), deleted: true, mod_time: mt() + chrono::Duration::seconds(2), ..Default::default() }
}

fn check_container(name: &str, file_infos: Vec<FileInfo>) {
    let go = vec_bytes(name);
    let mut x = stamped();
    for version in file_infos {
        x.add_version(version).unwrap_or_else(|error| panic!("{name}: AddVersion: {error:#}"));
    }
    let mine = x.append_to(Vec::new()).unwrap();
    assert_eq!(mine, go, "{}: Rust container differs from Go ({})", name, first_diff(&mine, &go));
    // and Rust must load Go's file and write it back unchanged
    let mut y = stamped();
    y.load(&go).unwrap_or_else(|error| panic!("{name}: Load of Go file: {error:#}"));
    let back = y.append_to(Vec::new()).unwrap();
    assert_eq!(back, go, "{}: load->append differs ({})", name, first_diff(&back, &go));
    eprintln!("  proven vs Go bytes: {:<34} {} bytes (full xl.meta)", name, go.len());
}

fn legacy_v1_object() -> XlMetaV1Object {
    XlMetaV1Object {
        version: "1.0.1".into(),
        format: "xl".into(),
        stat: StatInfo { size: 5, mod_time: mt(), name: "obj".into(), dir: false, mode: 0 },
        erasure: ErasureInfo {
            algorithm: "reedsolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 10485760,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            checksums: vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: vec![1, 2, 3] }],
        },
        meta: Some(HashMap::from([("etag".to_string(), "abc".to_string())])),
        parts: vec![ObjectPartInfo { e_tag: String::new(), number: 1, size: 5, actual_size: 5, mod_time: mt(), ..Default::default() }],
        data_dir: "legacy".into(),
        ..Default::default()
    }
}

/// legacy version in a v2 container
fn check_legacy_container() {
    let go = vec_bytes("xlmeta_legacy_single");
    let mut x = stamped();
    x.add_legacy(legacy_v1_object()).unwrap();
    let mine = x.append_to(Vec::new()).unwrap();
    assert_eq!(mine, go, "xlmeta_legacy_single: {}", first_diff(&mine, &go));
    let mut y = stamped();
    y.load(&go).unwrap();
    assert_eq!(y.append_to(Vec::new()).unwrap(), go, "xlmeta_legacy_single load->append");
    eprintln!("  proven vs Go bytes: {:<34} {} bytes (full xl.meta)", "xlmeta_legacy_single", go.len());
}

/// DeleteVersion of an object under a delete marker
fn check_after_delete_version_container() {
    let go = vec_bytes("xlmeta_after_delete_version");
    let mut x = stamped();
    x.add_version(inline_file_info(CONTAINER_VID1, ETAG1)).unwrap();
    x.add_version(delete_marker_file_info()).unwrap();
    x.delete_version(FileInfo { volume: "bucket".into(), name: "obj".into(), version_id: CONTAINER_VID1.into(), ..Default::default() }).unwrap();
    let mine = x.append_to(Vec::new()).unwrap();
    assert_eq!(mine, go, "xlmeta_after_delete_version: {}", first_diff(&mine, &go));
    eprintln!("  proven vs Go bytes: {:<34} {} bytes (full xl.meta)", "xlmeta_after_delete_version", go.len());
}

/// Whole xl.meta files (header + versions + inline data + CRC) built through AddVersion/AppendTo.
#[test]
fn go_vectors_xl_meta_containers() {
    check_container("xlmeta_inline_single", vec![inline_file_info(CONTAINER_VID1, ETAG1)]);
    check_container("xlmeta_inline_nullver", vec![inline_file_info("null", ("content-type", "text/plain"))]);
    check_container("xlmeta_versions_with_delete", vec![inline_file_info(CONTAINER_VID1, ETAG1), delete_marker_file_info(), three_part_file_info()]);
    check_container("xlmeta_delete_only", vec![delete_marker_file_info()]);
    check_legacy_container();
    check_after_delete_version_container();
}

/// format.json as written by Go (encoding/json of formatErasureV3).
#[test]
fn go_vectors_format_json() {
    let go = vec_bytes("format_erasure_json");
    let f: FormatErasureV3 = serde_json::from_slice(&go).unwrap();
    assert_eq!(f.erasure.sets[0].len(), 4);
    let back = serde_json::to_vec(&f).unwrap();
    assert_eq!(String::from_utf8_lossy(&back), String::from_utf8_lossy(&go), "format.json must re-serialise identically");
}

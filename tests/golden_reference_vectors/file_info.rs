use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::constants::{CONTAINER_DD1, CONTAINER_DD2, CONTAINER_VID1, CONTAINER_VID2, CONTAINER_VID3, ETAG1, HELLO};
use crate::vectors_info::{check_msgp_vector, erasure_info, file_info_replication_state, file_info_trailer, first_diff, mt, vec_bytes};
use crate::file_info_spec::FileInfoSpec;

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
    // The zero FileInfo: time.Time{} is year 1 and so is the default Time; decode must give back the
    // reference's bytes.
    let reference = vec_bytes("FileInfo_empty");
    let mut dec = FileInfo::default();
    assert!(dec.unmarshal_msg(&reference).unwrap().is_empty());
    let again = dec.marshal_msg(Vec::new()).unwrap();
    assert_eq!(again, reference, "FileInfo_empty: {}", first_diff(&again, &reference));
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
    let reference = vec_bytes("BucketMetadata_min");
    let mut dec = BucketMetadata::default();
    assert!(dec.unmarshal_msg(&reference).unwrap().is_empty());
    assert_eq!(dec.name, "b2");
    let again = dec.marshal_msg(Vec::new()).unwrap();
    assert_eq!(again, reference, "BucketMetadata_min: {}", first_diff(&again, &reference));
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
fn reference_vectors_file_info_bucket_metadata_pool_meta() {
    crate::compat::install_compat();
    check_file_info_vectors();
    check_bucket_metadata_vectors();
    // PoolMeta encodes into memory and cannot fail: its encoder returns the bytes.
    check_msgp_vector::<PoolMeta, _, _, _>("poolMeta", pool_meta_value(), |value: &PoolMeta, bytes| Ok(value.encode_msg(bytes)), PoolMeta::unmarshal_msg);
}

// The xl.meta stems live in s3lite-types: the writer carries the version stamp the drive would give it.
fn stamped() -> XlMetaV2 {
    XlMetaV2::with_settings(XlMetaSettings { version_unix: 1_700_000_000, ..Default::default() })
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
    let reference = vec_bytes(name);
    let mut x = stamped();
    for version in file_infos {
        x.add_version(version).unwrap_or_else(|error| panic!("{name}: AddVersion: {error:#}"));
    }
    let mine = x.append_to(Vec::new()).unwrap();
    assert_eq!(mine, reference, "{}: Rust container differs from the reference ({})", name, first_diff(&mine, &reference));
    // and Rust must load the reference's file and write it back unchanged
    let mut y = stamped();
    y.load(&reference).unwrap_or_else(|error| panic!("{name}: Load of the reference file: {error:#}"));
    let back = y.append_to(Vec::new()).unwrap();
    assert_eq!(back, reference, "{}: load->append differs ({})", name, first_diff(&back, &reference));
    eprintln!("  proven vs the reference bytes: {:<34} {} bytes (full xl.meta)", name, reference.len());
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
    let reference = vec_bytes("xlmeta_legacy_single");
    let mut x = stamped();
    x.add_legacy(legacy_v1_object()).unwrap();
    let mine = x.append_to(Vec::new()).unwrap();
    assert_eq!(mine, reference, "xlmeta_legacy_single: {}", first_diff(&mine, &reference));
    let mut y = stamped();
    y.load(&reference).unwrap();
    assert_eq!(y.append_to(Vec::new()).unwrap(), reference, "xlmeta_legacy_single load->append");
    eprintln!("  proven vs the reference bytes: {:<34} {} bytes (full xl.meta)", "xlmeta_legacy_single", reference.len());
}

/// DeleteVersion of an object under a delete marker
fn check_after_delete_version_container() {
    let reference = vec_bytes("xlmeta_after_delete_version");
    let mut x = stamped();
    x.add_version(inline_file_info(CONTAINER_VID1, ETAG1)).unwrap();
    x.add_version(delete_marker_file_info()).unwrap();
    x.delete_version(FileInfo { volume: "bucket".into(), name: "obj".into(), version_id: CONTAINER_VID1.into(), ..Default::default() }).unwrap();
    let mine = x.append_to(Vec::new()).unwrap();
    assert_eq!(mine, reference, "xlmeta_after_delete_version: {}", first_diff(&mine, &reference));
    eprintln!("  proven vs the reference bytes: {:<34} {} bytes (full xl.meta)", "xlmeta_after_delete_version", reference.len());
}

/// Whole xl.meta files (header + versions + inline data + CRC) built through AddVersion/AppendTo.
#[test]
fn reference_vectors_xl_meta_containers() {
    crate::compat::install_compat();
    check_container("xlmeta_inline_single", vec![inline_file_info(CONTAINER_VID1, ETAG1)]);
    check_container("xlmeta_inline_nullver", vec![inline_file_info("null", ("content-type", "text/plain"))]);
    check_container("xlmeta_versions_with_delete", vec![inline_file_info(CONTAINER_VID1, ETAG1), delete_marker_file_info(), three_part_file_info()]);
    check_container("xlmeta_delete_only", vec![delete_marker_file_info()]);
    check_legacy_container();
    check_after_delete_version_container();
}

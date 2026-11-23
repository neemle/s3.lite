use crate::cmd::HIGHWAY_HASH256_S;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo, ObjectPartInfo};
use crate::cmd::xl_storage_format_v2::{FileInfoRequest, XlMetaV2};
use s3lite_time::Timestamp;
use std::collections::HashMap;

const OLD_VERSION: &str = "11111111-1111-4111-8111-111111111111";
const NEW_VERSION: &str = "33333333-3333-4333-8333-333333333333";
const MARKER_VERSION: &str = "55555555-5555-4555-8555-555555555555";
const OLD_DIR: &str = "22222222-2222-4222-8222-222222222222";
const NEW_DIR: &str = "44444444-4444-4444-8444-444444444444";

fn object(version: &str, data_dir: &str, seconds: i64) -> FileInfo {
    FileInfo {
        volume: "bucket".into(),
        name: "object".into(),
        version_id: version.into(),
        data_dir: data_dir.into(),
        mod_time: Timestamp::from_secs_nanos(seconds, 0),
        size: 10,
        metadata: HashMap::from([("etag".to_string(), "abc".to_string())]),
        parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, mod_time: Timestamp::from_secs_nanos(seconds, 0), ..Default::default() }],
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            checksums: vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: Vec::new() }],
        },
        ..Default::default()
    }
}

fn request(version: &str) -> FileInfoRequest<'_> {
    FileInfoRequest { volume: "bucket", path: "object", version_id: version, incl_free_vers: false, all_parts: true }
}

fn reload(meta: &XlMetaV2) -> XlMetaV2 {
    let bytes = meta.append_to(Vec::new()).unwrap();
    let mut loaded = XlMetaV2::default();
    loaded.load(&bytes).unwrap();
    loaded
}

#[test]
fn a_version_chain_survives_a_write_and_a_load() {
    let mut meta = XlMetaV2::default();
    meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
    meta.add_version(object(NEW_VERSION, NEW_DIR, 2_000)).unwrap();
    let loaded = reload(&meta);

    let versions = loaded.list_versions("bucket", "object", true).unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].version_id, NEW_VERSION, "the newest version comes first");
    assert!(versions[0].is_latest);
    assert!(!versions[1].is_latest);
    assert_eq!(versions[1].successor_mod_time, versions[0].mod_time);
    assert_eq!(versions[0].num_versions, 2);

    assert_eq!(loaded.to_file_info_for(&request("")).unwrap().version_id, NEW_VERSION);
    let old = loaded.to_file_info_for(&request(OLD_VERSION)).unwrap();
    assert_eq!((old.version_id.as_str(), old.data_dir.as_str(), old.size), (OLD_VERSION, OLD_DIR, 10));
    assert_eq!(old.metadata["etag"], "abc");
}

#[test]
fn a_version_that_is_not_there_is_an_error() {
    let mut meta = XlMetaV2::default();
    meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
    let loaded = reload(&meta);
    assert!(loaded.to_file_info_for(&request("99999999-9999-4999-8999-999999999999")).is_err(), "an unknown version");
    assert!(loaded.to_file_info_for(&request("not a uuid")).is_err());
}

#[test]
fn the_data_directories_of_a_version_chain_are_told_apart() {
    let mut meta = XlMetaV2::default();
    meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
    meta.add_version(object(NEW_VERSION, NEW_DIR, 2_000)).unwrap();
    let loaded = reload(&meta);
    assert_eq!(loaded.shared_data_dir_count_str(OLD_VERSION, OLD_DIR), 0, "no other version uses the directory of the old one");
    assert_eq!(loaded.shared_data_dir_count_str(NEW_VERSION, OLD_DIR), 1, "the old version uses it besides the new one");
    assert_eq!(loaded.shared_data_dir_count_str("not a uuid", OLD_DIR), 0);
    assert_eq!(loaded.shared_data_dir_count_str(OLD_VERSION, "not a uuid"), 0);
    assert_eq!(loaded.shared_data_dir_count_str("null", OLD_DIR), 1, "the null version is the one without an id");
    let dirs = loaded.get_data_dirs().unwrap();
    assert_eq!(dirs.len(), 4, "the data directory and the inline key of each version");
    assert!(dirs.iter().any(|dir| dir == OLD_DIR));
    assert!(dirs.iter().any(|dir| dir == NEW_DIR));
    assert!(!loaded.is_latest_delete_marker());
}

#[test]
fn adding_a_version_twice_replaces_it() {
    let mut meta = XlMetaV2::default();
    meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
    meta.add_version(object(OLD_VERSION, NEW_DIR, 1_500)).unwrap();
    let versions = reload(&meta).list_versions("bucket", "object", false).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].data_dir, NEW_DIR);
}

#[test]
fn an_object_without_a_version_id_is_the_null_version() {
    let mut meta = XlMetaV2::default();
    meta.add_version(object("", OLD_DIR, 1_000)).unwrap();
    let versions = reload(&meta).list_versions("bucket", "object", false).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].version_id, "");
}

#[test]
fn a_delete_marker_hides_the_object_until_it_is_deleted() {
    let mut meta = XlMetaV2::default();
    meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
    let marker = FileInfo { deleted: true, ..object(MARKER_VERSION, "", 3_000) };
    meta.add_version(marker.clone()).unwrap();
    let loaded = reload(&meta);
    assert!(loaded.is_latest_delete_marker());
    assert!(loaded.to_file_info_for(&request("")).unwrap().deleted);
    assert_eq!(loaded.latest_modtime(), Timestamp::from_secs_nanos(3_000, 0));

    let mut edited = loaded;
    edited.delete_version(marker).unwrap();
    assert!(!edited.is_latest_delete_marker());
    assert_eq!(edited.to_file_info_for(&request("")).unwrap().version_id, OLD_VERSION);
}

#[test]
fn the_metadata_of_a_version_is_updated_in_place_but_not_for_a_delete_marker() {
    let mut meta = XlMetaV2::default();
    meta.add_version(object(OLD_VERSION, OLD_DIR, 1_000)).unwrap();
    meta.add_version(FileInfo { deleted: true, ..object(MARKER_VERSION, "", 3_000) }).unwrap();
    let mut update = object(OLD_VERSION, OLD_DIR, 1_000);
    update.metadata = HashMap::from([("etag".to_string(), "changed".to_string())]);
    meta.update_object_version(update).unwrap();
    assert_eq!(meta.to_file_info_for(&request(OLD_VERSION)).unwrap().metadata["etag"], "changed");

    assert!(meta.update_object_version(object(MARKER_VERSION, "", 3_000)).is_err(), "a delete marker has no object metadata");
    assert!(meta.update_object_version(object(NEW_VERSION, NEW_DIR, 2_000)).is_err(), "an unknown version");
}

#[test]
fn metadata_that_cannot_give_a_shard_size_is_not_written() {
    let mut broken = object(OLD_VERSION, OLD_DIR, 1_000);
    broken.parts[0].size = -1;
    assert!(XlMetaV2::default().add_version(broken).is_err());
}

#[test]
fn bytes_that_are_not_xl_meta_do_not_load() {
    assert!(XlMetaV2::default().load(b"not an xl.meta").is_err());
    assert!(XlMetaV2::default().load(&[]).is_err());
}

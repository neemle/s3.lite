//! The prefix of internal metadata keys at the xl.meta boundary: the process works with the logical prefix, xl.meta stores
//! the configured one (`S3LITE_INTERNAL_META_PREFIX`), and loading accepts both spellings.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use crate::cmd::*;
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};

fn prefixes() -> [MetaPrefix; 2] {
    [MetaPrefix::S3lite, upstream()]
}

fn contains(buffer: &[u8], needle: &str) -> bool {
    buffer.windows(needle.len()).any(|w| w == needle.as_bytes())
}

fn compression_key() -> String {
    format!("{RESERVED_METADATA_PREFIX}compression")
}

fn size_key() -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}actual-size")
}

fn version(object: &str, vid: &str, secs: i64) -> FileInfo {
    let mut file_info = new_file_info(object, 2, 2);
    file_info.volume = "bucket".to_string();
    file_info.name = object.to_string();
    file_info.version_id = vid.to_string();
    file_info.data_dir = uuid::Uuid::new_v4().to_string();
    file_info.size = 1000;
    file_info.mod_time = Timestamp::from_secs_nanos(secs, 0);
    file_info.erasure.index = 1;
    file_info.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, e_tag: "etag".into(), ..Default::default() }];
    file_info.metadata.insert("etag".to_string(), "0123456789abcdef".to_string());
    file_info.metadata.insert(compression_key(), "klauspost/compress/s2".to_string());
    file_info.metadata.insert(size_key(), "1000".to_string());
    file_info
}

fn file_info_request(vid: &str) -> FileInfoRequest<'_> {
    FileInfoRequest { volume: "bucket", path: "obj", version_id: vid, incl_free_vers: false, all_parts: true }
}

fn read(buffer: &[u8], version_id: &str) -> FileInfo {
    let mut x = XlMetaV2::default();
    x.load(buffer).unwrap();
    x.to_file_info_for(&file_info_request(version_id)).unwrap()
}

fn assert_logical(file_info: &FileInfo) {
    assert_eq!(file_info.metadata.get(&compression_key()).map(String::as_str), Some("klauspost/compress/s2"));
    assert_eq!(file_info.metadata.get(&size_key()).map(String::as_str), Some("1000"));
    assert_eq!(file_info.metadata.get("etag").map(String::as_str), Some("0123456789abcdef"));
    let internal: Vec<&String> = file_info.metadata.keys().filter(|k| k.to_ascii_lowercase().contains("-internal-")).collect();
    assert!(internal.iter().all(|k| k.to_ascii_lowercase().starts_with(RESERVED_METADATA_PREFIX_LOWER)), "{internal:?}");
}

#[test]
fn write_and_read_round_trip_under_each_prefix() {
    let version_id = uuid::Uuid::new_v4().to_string();
    for prefix in prefixes() {
        let mut x = XlMetaV2::with_prefix(prefix);
        x.add_version(version("obj", &version_id, 1_700_000_000)).unwrap();
        let buffer = x.append_to(Vec::new()).unwrap();
        let other = if prefix == MetaPrefix::S3lite { upstream() } else { MetaPrefix::S3lite };
        assert!(contains(&buffer, &format!("{}compression", prefix.canonical())), "{prefix:?}: stored under its prefix");
        assert!(contains(&buffer, &format!("{}actual-size", prefix.lower())), "{prefix:?}: lower-case keys keep their style");
        assert!(!contains(&buffer, other.canonical()) && !contains(&buffer, other.lower()), "{prefix:?}: nothing of the other prefix");
        assert_logical(&read(&buffer, &version_id));
    }
}

#[test]
fn a_mixed_volume_reads_both_prefixes_and_rewrites_with_the_configured_one() {
    let (v1, v2) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    let mut old = XlMetaV2::with_prefix(upstream());
    old.add_version(version("obj", &v1, 1_700_000_000)).unwrap();
    let old_buf = old.append_to(Vec::new()).unwrap();
    assert!(contains(&old_buf, upstream().canonical()));

    // A server on the default prefix opens that xl.meta and adds a newer version: the versions stay as stored.
    let mut x = XlMetaV2::with_prefix(MetaPrefix::S3lite);
    x.load(&old_buf).unwrap();
    x.add_version(version("obj", &v2, 1_700_000_100)).unwrap();
    let mixed = x.append_to(Vec::new()).unwrap();
    assert!(contains(&mixed, upstream().canonical()) && contains(&mixed, MetaPrefix::S3lite.canonical()));
    for version_id in [&v1, &v2] {
        assert_logical(&read(&mixed, version_id));
    }
    let mut all = XlMetaV2::default();
    all.load(&mixed).unwrap();
    let listed = all.list_versions("bucket", "obj", true).unwrap();
    assert_eq!(listed.len(), 2);
    listed.iter().for_each(assert_logical);

    // Updating the old version rewrites it with the configured prefix.
    let mut upd = XlMetaV2::with_prefix(MetaPrefix::S3lite);
    upd.load(&mixed).unwrap();
    let mut file_info = read(&mixed, &v1);
    file_info.metadata.insert("x-amz-meta-note".to_string(), "n".to_string());
    upd.update_object_version(file_info).unwrap();
    let updated = upd.append_to(Vec::new()).unwrap();
    assert!(!contains(&updated, upstream().canonical()) && !contains(&updated, upstream().lower()));
    assert_logical(&read(&updated, &v1));
}

#[test]
fn delete_marker_replication_state_survives_both_prefixes() {
    let vid = uuid::Uuid::new_v4().to_string();
    for prefix in prefixes() {
        let mut file_info = new_file_info("obj", 2, 2);
        file_info.volume = "bucket".to_string();
        file_info.version_id = vid.clone();
        file_info.deleted = true;
        file_info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
        file_info.metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}replication-status"), "arn1=COMPLETED;".to_string());
        let mut x = XlMetaV2::with_prefix(prefix);
        x.add_version(file_info).unwrap();
        let buffer = x.append_to(Vec::new()).unwrap();
        assert!(contains(&buffer, &format!("{}replication-status", prefix.lower())));
        let got = read(&buffer, &vid);
        assert!(got.deleted);
        assert_eq!(got.replication_state.replication_status_internal, "arn1=COMPLETED;", "{prefix:?}");
    }
}

const LEGACY_JSON: &str = r#"{"version":"1.0.1","format":"xl","stat":{"size":100,"modTime":"2026-11-13T21:41:08.847087893Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":1048576,"index":1,"distribution":[1,2,3,4],"checksum":[{"name":"part.1","algorithm":"highwayhash256S"}]},"meta":{"content-type":"binary/octet-stream","etag":"dc7c4408c448df478dcc4428388cc66c","x-older-internal-inline-data":"true","X-Older-Internal-actual-size":"100"},"parts":[{"number":1,"name":"part.1","etag":"","size":100,"actualSize":100}]}"#;

#[test]
fn legacy_json_metadata_is_read_with_either_prefix() {
    for prefix in prefixes() {
        let mut x = XlMetaV2::with_prefix(prefix);
        x.load_or_convert(LEGACY_JSON.as_bytes()).unwrap();
        let file_info = x.to_file_info_for(&file_info_request("")).unwrap();
        assert_eq!(file_info.metadata.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}inline-data")).map(String::as_str), Some("true"), "{prefix:?}");
        assert_eq!(file_info.metadata.get(&format!("{RESERVED_METADATA_PREFIX}actual-size")).map(String::as_str), Some("100"), "{prefix:?}");
        let buffer = x.append_to(Vec::new()).unwrap();
        assert!(contains(&buffer, &format!("{}actual-size", prefix.canonical())), "{prefix:?}: stored under the configured prefix");
    }
}

#[test]
fn two_internal_keys_for_one_name_both_keep_their_value() {
    let older_key = format!("{}actual-size", upstream().lower());
    let mut map = std::collections::HashMap::from([(size_key(), "product".to_string()), (older_key.clone(), "older".to_string())]);
    crate::cmd::xl_storage_meta_prefix::rekey_metadata(&mut map, upstream());
    assert_eq!(map.get(&older_key).map(String::as_str), Some("older"), "the key that has the name keeps it");
    assert_eq!(map.get(&size_key()).map(String::as_str), Some("product"), "the other keeps its own key");
}

#[test]
fn the_stored_versions_keep_the_internal_keys_in_the_spelling_on_the_volume() {
    let vid = uuid::Uuid::new_v4().to_string();
    let mut written = XlMetaV2::with_prefix(upstream());
    written.add_version(version("obj", &vid, 1_700_000_000)).unwrap();
    let mut x = XlMetaV2::default();
    x.load(&written.append_to(Vec::new()).unwrap()).unwrap();
    let versions = x.stored_versions().unwrap();
    assert_eq!(versions.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), [vid.as_str()]);
    let meta_sys = &versions[0].1.object_v2.as_ref().unwrap().meta_sys;
    assert!(meta_sys.contains_key(&format!("{}compression", upstream().canonical())), "stored under the spelling on the volume");
    assert!(!meta_sys.contains_key(&compression_key()), "not rewritten to the logical spelling");
    x.versions[0].meta = vec![0xc1];
    assert!(x.stored_versions().is_err(), "a version that does not decode is an error");
}

/// The prefix of the vendor name of an older server (any name that is not the default one).
fn upstream() -> MetaPrefix {
    MetaPrefix::upstream_of(&s3lite_kernel::domain::kernel::vendor::Vendor::new("older").expect("a vendor name"))
}

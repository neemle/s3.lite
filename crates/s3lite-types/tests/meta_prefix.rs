//! The prefix of internal metadata keys at the xl.meta boundary: the process works with the logical prefix, xl.meta stores
//! the configured one (`S3LITE_INTERNAL_META_PREFIX`), and loading accepts both spellings.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use s3lite_types::cmd::*;
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};

const PREFIXES: [MetaPrefix; 2] = [MetaPrefix::S3lite, MetaPrefix::Upstream];

fn contains(buf: &[u8], needle: &str) -> bool {
    buf.windows(needle.len()).any(|w| w == needle.as_bytes())
}

fn compression_key() -> String {
    format!("{RESERVED_METADATA_PREFIX}compression")
}

fn size_key() -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}actual-size")
}

fn version(object: &str, vid: &str, secs: i64) -> FileInfo {
    let mut fi = new_file_info(object, 2, 2);
    fi.volume = "bucket".to_string();
    fi.name = object.to_string();
    fi.version_id = vid.to_string();
    fi.data_dir = uuid::Uuid::new_v4().to_string();
    fi.size = 1000;
    fi.mod_time = Timestamp::from_secs_nanos(secs, 0);
    fi.erasure.index = 1;
    fi.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, e_tag: "etag".into(), ..Default::default() }];
    fi.metadata.insert("etag".to_string(), "0123456789abcdef".to_string());
    fi.metadata.insert(compression_key(), "klauspost/compress/s2".to_string());
    fi.metadata.insert(size_key(), "1000".to_string());
    fi
}

fn file_info_request(vid: &str) -> FileInfoRequest<'_> {
    FileInfoRequest { volume: "bucket", path: "obj", version_id: vid, incl_free_vers: false, all_parts: true }
}

fn read(buf: &[u8], vid: &str) -> FileInfo {
    let mut x = XlMetaV2::default();
    x.load(buf).unwrap();
    x.to_file_info_for(&file_info_request(vid)).unwrap()
}

fn assert_logical(fi: &FileInfo) {
    assert_eq!(fi.metadata.get(&compression_key()).map(String::as_str), Some("klauspost/compress/s2"));
    assert_eq!(fi.metadata.get(&size_key()).map(String::as_str), Some("1000"));
    assert_eq!(fi.metadata.get("etag").map(String::as_str), Some("0123456789abcdef"));
    let internal: Vec<&String> = fi.metadata.keys().filter(|k| k.to_ascii_lowercase().contains("-internal-")).collect();
    assert!(internal.iter().all(|k| k.to_ascii_lowercase().starts_with(RESERVED_METADATA_PREFIX_LOWER)), "{internal:?}");
}

#[test]
fn write_and_read_round_trip_under_each_prefix() {
    let vid = uuid::Uuid::new_v4().to_string();
    for p in PREFIXES {
        let mut x = XlMetaV2::with_prefix(p);
        x.add_version(version("obj", &vid, 1_700_000_000)).unwrap();
        let buf = x.append_to(Vec::new()).unwrap();
        let other = if p == MetaPrefix::S3lite { MetaPrefix::Upstream } else { MetaPrefix::S3lite };
        assert!(contains(&buf, &format!("{}compression", p.canonical())), "{p:?}: stored under its prefix");
        assert!(contains(&buf, &format!("{}actual-size", p.lower())), "{p:?}: lower-case keys keep their style");
        assert!(!contains(&buf, other.canonical()) && !contains(&buf, other.lower()), "{p:?}: nothing of the other prefix");
        assert_logical(&read(&buf, &vid));
    }
}

#[test]
fn a_mixed_volume_reads_both_prefixes_and_rewrites_with_the_configured_one() {
    let (v1, v2) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    let mut old = XlMetaV2::with_prefix(MetaPrefix::Upstream);
    old.add_version(version("obj", &v1, 1_700_000_000)).unwrap();
    let old_buf = old.append_to(Vec::new()).unwrap();
    assert!(contains(&old_buf, MetaPrefix::Upstream.canonical()));

    // A server on the default prefix opens that xl.meta and adds a newer version: the versions stay as stored.
    let mut x = XlMetaV2::with_prefix(MetaPrefix::S3lite);
    x.load(&old_buf).unwrap();
    x.add_version(version("obj", &v2, 1_700_000_100)).unwrap();
    let mixed = x.append_to(Vec::new()).unwrap();
    assert!(contains(&mixed, MetaPrefix::Upstream.canonical()) && contains(&mixed, MetaPrefix::S3lite.canonical()));
    for vid in [&v1, &v2] {
        assert_logical(&read(&mixed, vid));
    }
    let mut all = XlMetaV2::default();
    all.load(&mixed).unwrap();
    let listed = all.list_versions("bucket", "obj", true).unwrap();
    assert_eq!(listed.len(), 2);
    listed.iter().for_each(assert_logical);

    // Updating the old version rewrites it with the configured prefix.
    let mut upd = XlMetaV2::with_prefix(MetaPrefix::S3lite);
    upd.load(&mixed).unwrap();
    let mut fi = read(&mixed, &v1);
    fi.metadata.insert("x-amz-meta-note".to_string(), "n".to_string());
    upd.update_object_version(fi).unwrap();
    let updated = upd.append_to(Vec::new()).unwrap();
    assert!(!contains(&updated, MetaPrefix::Upstream.canonical()) && !contains(&updated, MetaPrefix::Upstream.lower()));
    assert_logical(&read(&updated, &v1));
}

#[test]
fn delete_marker_replication_state_survives_both_prefixes() {
    let vid = uuid::Uuid::new_v4().to_string();
    for p in PREFIXES {
        let mut fi = new_file_info("obj", 2, 2);
        fi.volume = "bucket".to_string();
        fi.version_id = vid.clone();
        fi.deleted = true;
        fi.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
        fi.metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}replication-status"), "arn1=COMPLETED;".to_string());
        let mut x = XlMetaV2::with_prefix(p);
        x.add_version(fi).unwrap();
        let buf = x.append_to(Vec::new()).unwrap();
        assert!(contains(&buf, &format!("{}replication-status", p.lower())));
        let got = read(&buf, &vid);
        assert!(got.deleted);
        assert_eq!(got.replication_state.replication_status_internal, "arn1=COMPLETED;", "{p:?}");
    }
}

const LEGACY_JSON: &str = r#"{"version":"1.0.1","format":"xl","stat":{"size":100,"modTime":"2026-11-13T21:41:08.847087893Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":1048576,"index":1,"distribution":[1,2,3,4],"checksum":[{"name":"part.1","algorithm":"highwayhash256S"}]},"meta":{"content-type":"binary/octet-stream","etag":"dc7c4408c448df478dcc4428388cc66c","x-minio-internal-inline-data":"true","X-Minio-Internal-actual-size":"100"},"parts":[{"number":1,"name":"part.1","etag":"","size":100,"actualSize":100}]}"#;

#[test]
fn legacy_json_metadata_is_read_with_either_prefix() {
    for p in PREFIXES {
        let mut x = XlMetaV2::with_prefix(p);
        x.load_or_convert(LEGACY_JSON.as_bytes()).unwrap();
        let fi = x.to_file_info_for(&file_info_request("")).unwrap();
        assert_eq!(fi.metadata.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}inline-data")).map(String::as_str), Some("true"), "{p:?}");
        assert_eq!(fi.metadata.get(&format!("{RESERVED_METADATA_PREFIX}actual-size")).map(String::as_str), Some("100"), "{p:?}");
        let buf = x.append_to(Vec::new()).unwrap();
        assert!(contains(&buf, &format!("{}actual-size", p.canonical())), "{p:?}: stored under the configured prefix");
    }
}

#[test]
fn file_info_changes_prefix_on_the_wire_and_back() {
    let fi = version("obj", &uuid::Uuid::new_v4().to_string(), 1_700_000_000);
    let wire = fi.clone().for_wire(MetaPrefix::Upstream);
    assert!(wire.metadata.contains_key("X-Minio-Internal-compression") && wire.metadata.contains_key("x-minio-internal-actual-size"));
    assert!(wire.metadata.contains_key("etag"), "plain keys are not touched");
    assert_eq!(wire.from_wire().metadata, fi.metadata);
    assert_eq!(fi.clone().for_wire(MetaPrefix::S3lite).metadata, fi.metadata);
    let versions = FileInfoVersions { versions: vec![fi.clone()], ..Default::default() };
    assert!(versions.clone().for_wire(MetaPrefix::Upstream).versions[0].metadata.contains_key("X-Minio-Internal-compression"));
    assert_eq!(versions.for_wire(MetaPrefix::Upstream).from_wire().versions[0].metadata, fi.metadata);
}

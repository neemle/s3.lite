//! What a check of a volume reads from an `xl.meta` is what the file holds: decoded from its bytes, not from what the loader
//! made of it (it writes an old delete marker that carries a replication timestamp again, under the prefix the process stores).
use crate::cmd::*;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_time::Timestamp;

fn older() -> MetaPrefix {
    MetaPrefix::upstream_of(&Vendor::new("older").expect("a vendor name"))
}

/// An `xl.meta` of the older server with one delete marker that carries a replication timestamp, as a writer of the format
/// before 2 left it: the version of the metadata is 1 (the CRC of the metadata follows it).
fn marker_of_format_one(vid: &str) -> Vec<u8> {
    let mut file_info = new_file_info("obj", 2, 2);
    file_info.volume = "bucket".to_string();
    file_info.version_id = vid.to_string();
    file_info.deleted = true;
    file_info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    file_info.metadata.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}replication-timestamp"), "2024-01-01T00:00:00Z".to_string());
    let mut x = XlMetaV2::with_prefix(older());
    x.add_version(file_info).unwrap();
    let mut buffer = x.append_to(Vec::new()).unwrap();
    let start = match buffer[8] {
        0xc4 => 10,
        0xc5 => 11,
        0xc6 => 13,
        other => panic!("the metadata is not a bin: {other:#x}"),
    };
    let len = match buffer[8] {
        0xc4 => usize::from(buffer[9]),
        0xc5 => usize::from(u16::from_be_bytes([buffer[9], buffer[10]])),
        _ => u32::from_be_bytes([buffer[9], buffer[10], buffer[11], buffer[12]]) as usize,
    };
    assert_eq!(buffer[start + 1], XL_META_VERSION, "the version of the metadata");
    buffer[start + 1] = 1;
    let crc = xxhash_rust::xxh64::xxh64(&buffer[start..start + len], 0) as u32;
    assert_eq!(buffer[start + len], 0xce);
    buffer[start + len + 1..start + len + 5].copy_from_slice(&crc.to_be_bytes());
    buffer
}

fn keys_of(versions: &[(String, XlMetaV2Version)]) -> Vec<String> {
    versions.iter().flat_map(|(_, version)| version.delete_marker.iter().flat_map(|marker| marker.meta_sys.keys().cloned())).collect()
}

#[test]
fn an_old_marker_is_read_with_the_keys_the_volume_holds() {
    let vid = uuid::Uuid::new_v4().to_string();
    let buffer = marker_of_format_one(&vid);
    let versions = XlMetaV2::stored_versions_of(&buffer).unwrap();
    assert_eq!(versions.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), [vid.as_str()]);
    assert_eq!(keys_of(&versions), [format!("{}replication-timestamp", older().lower())], "the spelling of the volume");

    // the loader writes such a marker again under the prefix of the process: what the check must not look at
    let mut loaded = XlMetaV2::default();
    loaded.load(&buffer).unwrap();
    assert_eq!(keys_of(&loaded.stored_versions().unwrap()), [format!("{RESERVED_METADATA_PREFIX_LOWER}replication-timestamp")]);
}

#[test]
fn the_bytes_that_are_no_indexed_xl_meta_are_read_the_way_the_loader_does() {
    assert!(XlMetaV2::stored_versions_of(b"not an xl.meta").is_err());
    let legacy = br#"{"version":"1.0.1","format":"xl","stat":{"size":1,"modTime":"2026-11-13T21:41:08.847087893Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":1,"parity":1,"blockSize":1048576,"index":1,"distribution":[1,2],"checksum":[{"name":"part.1","algorithm":"highwayhash256S"}]},"meta":{"etag":"d41d8cd98f00b204e9800998ecf8427e"},"parts":[{"number":1,"name":"part.1","etag":"","size":1,"actualSize":1}]}"#;
    assert_eq!(XlMetaV2::stored_versions_of(legacy).unwrap().len(), 1, "an xl.json is a version of a legacy object");
    let mut damaged = marker_of_format_one(&uuid::Uuid::new_v4().to_string());
    damaged.truncate(damaged.len() - 12);
    assert!(XlMetaV2::stored_versions_of(&damaged).is_err());
}

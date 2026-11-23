use s3lite_msgp as msgp;
use crate::codec_check_tests::codec;
use crate::reloc::usage_cache::{
    AllTierStats, CurrentScannerCycle, DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS,
    DATA_USAGE_BUCKET_LEN, DATA_USAGE_BUCKET_LEN_V1, DATA_USAGE_CACHE_VER_CURRENT,
    DATA_USAGE_CACHE_VER_V1, DATA_USAGE_CACHE_VER_V2, DATA_USAGE_CACHE_VER_V3,
    DATA_USAGE_CACHE_VER_V4, DATA_USAGE_CACHE_VER_V5, DATA_USAGE_CACHE_VER_V6,
    DATA_USAGE_CACHE_VER_V7, DATA_USAGE_CACHE_VER_V9, DATA_USAGE_VERSION_LEN, DataUsageCache,
    DataUsageCacheInfo, DataUsageCacheV2, DataUsageCacheV3, DataUsageCacheV4, DataUsageCacheV5,
    DataUsageCacheV6, DataUsageCacheV7, DataUsageEntry, ReplicationConfig, SizeHistogram,
    SizeSummary, TierStats, VersionsHistogram, hash_path, new_all_tier_stats,
};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::usage_cache_tests::entry_its::{children, keys};
use crate::usage_cache_tests::that_cache::{bytes_of, full_cache};

#[test]
fn a_cache_file_reads_back_the_cache_it_was_written_from() {
    let cache = full_cache();
    let file = bytes_of(&cache);
    assert_eq!(file[0], DATA_USAGE_CACHE_VER_CURRENT);
    let mut read = DataUsageCache::default();
    read.deserialize(&mut &file[..]).unwrap();
    assert_eq!((read.info.name.as_str(), read.info.next_cycle, read.info.skip_healing), ("bucket", 7, true));
    assert_eq!(read.info.last_update, cache.info.last_update);
    assert_eq!(keys(&read), keys(&cache));
    let tiered = read.find("bucket/b").unwrap();
    assert!(tiered.compacted);
    assert_eq!((tiered.size, tiered.objects, tiered.delete_markers), (9, 2, 1));
    assert_eq!(tiered.all_tier_stats.unwrap().tiers["COLD"].total_size, 4);

    let mut retired = file.clone();
    retired[0] = DATA_USAGE_CACHE_VER_V9;
    let mut newer = DataUsageCache::default();
    newer.deserialize(&mut &retired[..]).unwrap();
    assert_eq!(keys(&newer), keys(&cache), "version 9 differs only by an ignored key");
}

#[test]
fn a_cache_file_that_cannot_be_read_is_an_error() {
    let mut cache = DataUsageCache::default();
    let file = bytes_of(&full_cache());
    let error = |bytes: &[u8]| DataUsageCache::default().deserialize(&mut &bytes[..]).unwrap_err().to_string();

    assert_eq!(error(&[]), "unexpected EOF");
    assert!(error(&[DATA_USAGE_CACHE_VER_V1]).contains("deprecated"));
    assert_eq!(error(&[0xee]), "dataUsageCache: unknown version: 238");
    assert!(!error(&file[..file.len() - 3]).is_empty(), "a cut compressed stream");
    for version in [DATA_USAGE_CACHE_VER_CURRENT, DATA_USAGE_CACHE_VER_V2, DATA_USAGE_CACHE_VER_V9] {
        assert!(!error(&[version, 1, 2, 3]).is_empty(), "version {version}: not compressed at all");
    }
    let not_msgp = zstd::stream::encode_all(&[0xc1_u8][..], 1).unwrap();
    for version in [DATA_USAGE_CACHE_VER_CURRENT, DATA_USAGE_CACHE_VER_V2, DATA_USAGE_CACHE_VER_V3, DATA_USAGE_CACHE_VER_V4, DATA_USAGE_CACHE_VER_V5, DATA_USAGE_CACHE_VER_V6, DATA_USAGE_CACHE_VER_V7] {
        let mut broken = vec![version];
        broken.extend_from_slice(&not_msgp);
        assert!(!error(&broken).is_empty(), "version {version} with bytes that are no cache");
    }
    assert!(cache.deserialize(&mut &file[..]).is_ok());
}

#[test]
fn a_failing_destination_is_a_failed_save() {
    struct Failing(usize);
    impl std::io::Write for Failing {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.0 == 0 {
                return Err(std::io::Error::other("disk full"));
            }
            self.0 -= 1;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let cache = full_cache();
    assert!(cache.serialize_to(&mut Failing(0)).unwrap_err().to_string().contains("disk full"), "the version byte");
    assert!(cache.serialize_to(&mut Failing(1)).unwrap_err().to_string().contains("disk full"), "the compressed body");
}

/// Whether a cache of `version` decodes `bytes`.
fn decodes(version: u8, bytes: &[u8]) -> bool {
    match version {
        DATA_USAGE_CACHE_VER_V2 => DataUsageCacheV2::default().unmarshal_msg(bytes).is_ok(),
        DATA_USAGE_CACHE_VER_V3 => DataUsageCacheV3::default().unmarshal_msg(bytes).is_ok(),
        DATA_USAGE_CACHE_VER_V4 => DataUsageCacheV4::default().unmarshal_msg(bytes).is_ok(),
        DATA_USAGE_CACHE_VER_V5 => DataUsageCacheV5::default().unmarshal_msg(bytes).is_ok(),
        DATA_USAGE_CACHE_VER_V6 => DataUsageCacheV6::default().unmarshal_msg(bytes).is_ok(),
        DATA_USAGE_CACHE_VER_V7 => DataUsageCacheV7::default().unmarshal_msg(bytes).is_ok(),
        other => panic!("no legacy cache of version {other}"),
    }
}

/// The payload of a cache file of an older version, compressed. A decoder must refuse every strict prefix of it.
pub(super) fn compressed(version: u8, payload: Vec<u8>) -> Vec<u8> {
    for length in 0..payload.len() {
        assert!(!decodes(version, &payload[..length]), "version {version}: a prefix of {length} bytes must not decode");
    }
    let mut file = vec![version];
    file.extend(zstd::stream::encode_all(&payload[..], 1).unwrap());
    file
}

fn info_bytes(name: &str) -> Vec<u8> {
    DataUsageCacheInfo { name: name.into(), next_cycle: 3, ..Default::default() }.marshal_msg(Vec::new())
}

/// `{"Info": .., "Cache": {key: entry, ..}}`, the layout of every cache file version.
pub(super) fn legacy_file(name: &str, entries: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "Info");
    bytes.extend(info_bytes(name));
    bytes = msgp::append_string(bytes, "Cache");
    bytes = msgp::append_map_header(bytes, entries.len() as u32);
    for (key, encoded) in entries {
        bytes = msgp::append_string(bytes, key);
        bytes.extend(encoded);
    }
    bytes
}

pub(super) fn string_array(items: &[&str]) -> Vec<u8> {
    let mut bytes = msgp::append_array_header(Vec::new(), items.len() as u32);
    for item in items {
        bytes = msgp::append_string(bytes, item);
    }
    bytes
}

fn uint_array(items: &[u64]) -> Vec<u8> {
    let mut bytes = msgp::append_array_header(Vec::new(), items.len() as u32);
    for item in items {
        bytes = msgp::append_uint64(bytes, *item);
    }
    bytes
}

pub(super) fn histogram(counts_from_first: &[u64], length: usize) -> Vec<u8> {
    let mut counts = counts_from_first.to_vec();
    counts.resize(length, 0);
    uint_array(&counts)
}

pub(super) fn tuple_header(fields: u32) -> Vec<u8> {
    msgp::append_array_header(Vec::new(), fields)
}

/// A legacy V2/V3 entry: size, objects, histogram, children.
fn size_first(sizes: &[u8], kids: &[u8]) -> Vec<u8> {
    let mut bytes = tuple_header(4);
    bytes = msgp::append_int64(bytes, 11);
    bytes = msgp::append_uint64(bytes, 2);
    bytes.extend(sizes);
    bytes.extend(kids);
    bytes
}

/// A legacy V4 entry: children, size, objects, histogram.
fn kids_first(sizes: &[u8], kids: &[u8]) -> Vec<u8> {
    let mut bytes = tuple_header(4);
    bytes.extend(kids);
    bytes = msgp::append_int64(bytes, 11);
    bytes = msgp::append_uint64(bytes, 2);
    bytes.extend(sizes);
    bytes
}

/// A legacy V5 entry: children, size, objects, versions, histogram, compacted.
fn with_versions(sizes: &[u8], kids: &[u8]) -> Vec<u8> {
    let mut bytes = tuple_header(6);
    bytes.extend(kids);
    bytes = msgp::append_int64(bytes, 11);
    bytes = msgp::append_uint64(bytes, 2);
    bytes = msgp::append_uint64(bytes, 4);
    bytes.extend(sizes);
    bytes = msgp::append_bool(bytes, false);
    bytes
}

/// Reads a legacy cache file of `version` and checks the migrated entries (the root keeps its numbers and has children, the leaf was compacted).
fn check_migrated_legacy_cache(version: u8, payload: Vec<u8>) {
    let mut cache = DataUsageCache::default();
    cache.deserialize(&mut &compressed(version, payload)[..]).unwrap();
    assert_eq!((cache.info.name.as_str(), cache.info.next_cycle), ("bucket", 3), "version {version}");
    let root = cache.find("bucket").unwrap();
    assert_eq!((root.size, root.objects, root.obj_sizes.0[0]), (11, 2, 1), "version {version}");
    assert!(!root.compacted, "the root of version {version} has children");
    assert!(cache.find("bucket/leaf").unwrap().compacted, "a childless entry of version {version} was compacted");
    assert_eq!(root.versions, 0, "the versions of version 5 are not migrated");
}

#[test]
fn caches_of_the_first_versions_get_the_compacted_flag_from_their_shape() {
    // V2 and V3: [size, objects, histogram, children]; V4: [children, size, objects, histogram]; V5: with versions + compacted
    let sizes = histogram(&[1], DATA_USAGE_BUCKET_LEN);
    let children = string_array(&["bucket/leaf"]);
    let none = string_array(&[]);

    let files = [
        (DATA_USAGE_CACHE_VER_V2, legacy_file("bucket", vec![("bucket", size_first(&sizes, &children)), ("bucket/leaf", size_first(&sizes, &none))])),
        (DATA_USAGE_CACHE_VER_V3, legacy_file("bucket", vec![("bucket", size_first(&sizes, &children)), ("bucket/leaf", size_first(&sizes, &none))])),
        (DATA_USAGE_CACHE_VER_V4, legacy_file("bucket", vec![("bucket", kids_first(&sizes, &children)), ("bucket/leaf", kids_first(&sizes, &none))])),
        (DATA_USAGE_CACHE_VER_V5, legacy_file("bucket", vec![("bucket", with_versions(&sizes, &children)), ("bucket/leaf", with_versions(&sizes, &none))])),
    ];
    for (version, payload) in files {
        check_migrated_legacy_cache(version, payload);
    }

    // a childless root is not compacted
    let payload = legacy_file("bucket", vec![("bucket", size_first(&sizes, &none))]);
    let mut cache = DataUsageCache::default();
    cache.deserialize(&mut &compressed(DATA_USAGE_CACHE_VER_V2, payload)[..]).unwrap();
    assert!(!cache.find("bucket").unwrap().compacted);
}

#[test]
fn a_cache_of_version_six_keeps_its_versions_and_compacted_flag() {
    let mut entry_bytes = tuple_header(6);
    entry_bytes.extend(string_array(&["bucket/leaf"]));
    entry_bytes = msgp::append_int64(entry_bytes, 5);
    entry_bytes = msgp::append_uint64(entry_bytes, 1);
    entry_bytes = msgp::append_uint64(entry_bytes, 3);
    entry_bytes.extend(histogram(&[0, 1], DATA_USAGE_BUCKET_LEN));
    entry_bytes = msgp::append_bool(entry_bytes, true);

    let mut cache = DataUsageCache::default();
    let file = compressed(DATA_USAGE_CACHE_VER_V6, legacy_file("bucket", vec![("bucket", entry_bytes)]));
    cache.deserialize(&mut &file[..]).unwrap();
    let root = cache.find("bucket").unwrap();
    assert_eq!((root.size, root.objects, root.versions, root.compacted), (5, 1, 3, true));
    assert_eq!(root.obj_sizes.0[1], 1);
}

/// The root entry of a version 7 cache file: a map with the size histogram of the old intervals and a tier statistics field.
pub(super) fn version_seven_root_entry() -> Vec<u8> {
    let mut entry_bytes = msgp::append_map_header(Vec::new(), 9);
    for (key, value) in [("sz", 5_i64), ("os", 1), ("vs", 2), ("dms", 1)] {
        entry_bytes = msgp::append_string(entry_bytes, key);
        entry_bytes = msgp::append_int64(entry_bytes, value);
    }
    entry_bytes = msgp::append_string(entry_bytes, "ch");
    entry_bytes.extend(string_array(&["bucket/leaf"]));
    entry_bytes = msgp::append_string(entry_bytes, "szs");
    entry_bytes.extend(histogram(&[1, 2, 3, 4, 5, 6, 7], DATA_USAGE_BUCKET_LEN_V1));
    entry_bytes = msgp::append_string(entry_bytes, "vh");
    entry_bytes.extend(histogram(&[0, 4], DATA_USAGE_VERSION_LEN));
    entry_bytes = msgp::append_string(entry_bytes, "ats");
    entry_bytes = msgp::append_nil(entry_bytes);
    entry_bytes = msgp::append_string(entry_bytes, "c");
    entry_bytes = msgp::append_bool(entry_bytes, true);
    entry_bytes
}

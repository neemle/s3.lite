use s3lite_msgp as msgp;
use s3lite_types::reloc::usage_cache::{DATA_USAGE_BUCKET_LEN, DATA_USAGE_BUCKET_LEN_V1, DATA_USAGE_VERSION_LEN, DataUsageCache, DataUsageCacheInfo, DataUsageCacheV2, DataUsageCacheV7};
use crate::stored_constants::{DATA_USAGE_CACHE_VER_CURRENT, DATA_USAGE_CACHE_VER_V1, DATA_USAGE_CACHE_VER_V2, DATA_USAGE_CACHE_VER_V3, DATA_USAGE_CACHE_VER_V4, DATA_USAGE_CACHE_VER_V5, DATA_USAGE_CACHE_VER_V6, DATA_USAGE_CACHE_VER_V7, DATA_USAGE_CACHE_VER_V9};
use crate::usage_cache_tests::entry_its::keys;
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

/// The payload of a cache file of an older version, compressed. A decoder of a version the crate exports must refuse
/// every strict prefix of it.
pub(super) fn compressed(version: u8, payload: Vec<u8>) -> Vec<u8> {
    for length in 0..payload.len() {
        let prefix = &payload[..length];
        let accepted = match version {
            2 => DataUsageCacheV2::default().unmarshal_msg(prefix).is_ok(),
            7 => DataUsageCacheV7::default().unmarshal_msg(prefix).is_ok(),
            _ => false,
        };
        assert!(!accepted, "version {version}: a prefix of {length} bytes must not decode");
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

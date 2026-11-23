use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use crate::constants::{MOD_NS, NEW_LEN, V1_LEN, VID};
use crate::v7_entry::V7Entry;

// ---- a minimal msgpack writer (independent of s3.lite::vendor::msgp) ----

pub(super) fn str_(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if text.len() < 32 {
        out.push(0xa0 | text.len() as u8);
    } else {
        out.push(0xd9);
        out.push(text.len() as u8);
    }
    out.extend_from_slice(text.as_bytes());
    out
}

pub(super) fn arr(n: usize) -> Vec<u8> {
    if n < 16 {
        vec![0x90 | n as u8]
    } else {
        let mut out = vec![0xdc];
        out.extend_from_slice(&(n as u16).to_be_bytes());
        out
    }
}

pub(super) fn map(n: usize) -> Vec<u8> {
    assert!(n < 16);
    vec![0x80 | n as u8]
}

/// unsigned, smallest encoding (msgp AppendUint64)
pub(super) fn msgp_uint(number: u64) -> Vec<u8> {
    match number {
        0..=127 => vec![number as u8],
        128..=255 => vec![0xcc, number as u8],
        256..=65535 => cat(&[&[0xcd], &(number as u16).to_be_bytes()]),
        65536..=0xffff_ffff => cat(&[&[0xce], &(number as u32).to_be_bytes()]),
        _ => cat(&[&[0xcf], &number.to_be_bytes()]),
    }
}

/// signed int64 that tinylib writes as int64 (values that do not fit 32 bits)
pub(super) fn i64_(number: i64) -> Vec<u8> {
    assert!(number > i32::MAX as i64 || number < i32::MIN as i64);
    cat(&[&[0xd3], &number.to_be_bytes()])
}

pub(super) fn bin(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() <= 255 {
        cat(&[&[0xc4, bytes.len() as u8], bytes])
    } else {
        cat(&[&[0xc5], &(bytes.len() as u16).to_be_bytes(), bytes])
    }
}

fn time_(secs: i64, ns: u32) -> Vec<u8> {
    cat(&[&[0xc7, 12, 5], &secs.to_be_bytes(), &ns.to_be_bytes()])
}

pub(super) fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|part| part.iter().copied()).collect()
}

// dataUsageBucketLenV1

fn hist(values: &[u64]) -> Vec<u8> {
    let mut test_arr = arr(values.len());
    for value in values {
        test_arr.extend(msgp_uint(*value));
    }
    test_arr
}

fn children(texts: &[&str]) -> Vec<u8> {
    let mut test_arr = arr(texts.len());
    for k in texts {
        test_arr.extend(str_(k));
    }
    test_arr
}

fn info() -> Vec<u8> {
    // dataUsageCacheInfo: Name, NextCycle (uint32), LastUpdate (time), SkipHealing
    cat(&[&map(4), &str_("Name"), &str_("/"), &str_("NextCycle"), &msgp_uint(7), &str_("LastUpdate"), &time_(1_700_000_000, 0), &str_("SkipHealing"), &[0xc3]])
}

fn zstd_file(ver: u8, msgp: &[u8]) -> Vec<u8> {
    let mut out = vec![ver];
    out.extend(zstd::stream::encode_all(msgp, 1).unwrap());
    out
}

fn nonzero_hist_new() -> Vec<u64> {
    let mut histogram = vec![0u64; NEW_LEN];
    histogram[0] = 4;
    histogram[5] = 2;
    histogram
}

/// cache with two entries: "/" (child "b") and "b" (leaf), entry bytes supplied by the closure
fn cache_bytes(entry_root: Vec<u8>, entry_leaf: Vec<u8>) -> Vec<u8> {
    cat(&[&map(2), &str_("Info"), &info(), &str_("Cache"), &map(2), &str_("/"), &entry_root, &str_("b"), &entry_leaf])
}

fn tuple_v2_v3(size: u64, objects: u64, kids: &[&str]) -> Vec<u8> {
    cat(&[&arr(4), &msgp_uint(size), &msgp_uint(objects), &hist(&nonzero_hist_new()), &children(kids)])
}

fn tuple_v4(size: u64, objects: u64, kids: &[&str]) -> Vec<u8> {
    cat(&[&arr(4), &children(kids), &msgp_uint(size), &msgp_uint(objects), &hist(&nonzero_hist_new())])
}

fn tuple_v5_v6(size: u64, objects: u64, versions: u64, kids: &[&str], compacted: bool) -> Vec<u8> {
    cat(&[&arr(6), &children(kids), &msgp_uint(size), &msgp_uint(objects), &msgp_uint(versions), &hist(&nonzero_hist_new()), &[if compacted { 0xc3 } else { 0xc2 }]])
}

fn load(file: &[u8]) -> DataUsageCache {
    let mut data_usage_cache = DataUsageCache::default();
    data_usage_cache.deserialize(&mut &file[..]).unwrap_or_else(|error| panic!("deserialize: {error:#}"));
    data_usage_cache
}

fn check_common(data_usage_cache: &DataUsageCache) {
    check_common_info(data_usage_cache);
    check_common_entries(data_usage_cache);
}

fn check_common_info(data_usage_cache: &DataUsageCache) {
    assert_eq!(data_usage_cache.info.name, "/");
    assert_eq!(data_usage_cache.info.next_cycle, 7);
    assert!(data_usage_cache.info.skip_healing);
    assert_eq!(data_usage_cache.info.last_update.timestamp(), 1_700_000_000);
}

fn check_common_entries(data_usage_cache: &DataUsageCache) {
    assert_eq!(data_usage_cache.cache.len(), 2);
    let root = &data_usage_cache.cache["/"];
    assert_eq!((root.size, root.objects), (1000, 30));
    assert!(root.children.contains("b") && root.children.len() == 1);
    assert_eq!(root.obj_sizes.0.to_vec(), nonzero_hist_new());
    let leaf = &data_usage_cache.cache["b"];
    assert_eq!((leaf.size, leaf.objects), (10, 3));
    assert!(leaf.children.is_empty());
}

#[test]
fn legacy_usage_cache_v2_v3_v4_migrate_with_computed_compaction() {
    let cases: Vec<(u8, fn(u64, u64, &[&str]) -> Vec<u8>)> = vec![(2, tuple_v2_v3), (3, tuple_v2_v3), (4, tuple_v4)];
    for (ver, mk) in cases {
        let file = zstd_file(ver, &cache_bytes(mk(1000, 30, &["b"]), mk(10, 3, &[])));
        let data_usage_cache = load(&file);
        check_common(&data_usage_cache);
        // Go: Compacted = len(Children) == 0 && key != Info.Name
        assert!(!data_usage_cache.cache["/"].compacted, "v{ver} root");
        assert!(data_usage_cache.cache["b"].compacted, "v{ver} leaf");
        // no versions in these formats
        assert_eq!(data_usage_cache.cache["/"].versions, 0);
    }
}

#[test]
fn legacy_usage_cache_v5_drops_versions_and_recomputes_compaction() {
    // V5 entries carry Versions and Compacted, the Go migration copies neither (it recomputes Compacted)
    let file = zstd_file(5, &cache_bytes(tuple_v5_v6(1000, 30, 99, &["b"], true), tuple_v5_v6(10, 3, 99, &[], false)));
    let data_usage_cache = load(&file);
    check_common(&data_usage_cache);
    assert!(!data_usage_cache.cache["/"].compacted);
    assert!(data_usage_cache.cache["b"].compacted);
    assert_eq!(data_usage_cache.cache["/"].versions, 0);
}

#[test]
fn legacy_usage_cache_v6_keeps_versions_and_compacted() {
    let file = zstd_file(6, &cache_bytes(tuple_v5_v6(1000, 30, 99, &["b"], true), tuple_v5_v6(10, 3, 5, &[], false)));
    let data_usage_cache = load(&file);
    check_common(&data_usage_cache);
    assert!(data_usage_cache.cache["/"].compacted);
    assert!(!data_usage_cache.cache["b"].compacted);
    assert_eq!((data_usage_cache.cache["/"].versions, data_usage_cache.cache["b"].versions), (99, 5));
}

fn v7_entry(entry: &V7Entry<'_>) -> Vec<u8> {
    // msgp map, short keys: ch sz os vs dms szs vh c (ats is omitempty and nil)
    cat(&[
        &map(8),
        &str_("ch"), &children(entry.kids),
        &str_("sz"), &msgp_uint(entry.size),
        &str_("os"), &msgp_uint(entry.objects),
        &str_("vs"), &msgp_uint(entry.versions),
        &str_("dms"), &msgp_uint(1),
        &str_("szs"), &hist(entry.szs),
        &str_("vh"), &hist(&[1, 2, 3, 4, 5, 6, 7]),
        &str_("c"), &[if entry.compacted { 0xc3 } else { 0xc2 }],
    ])
}

#[test]
fn legacy_usage_cache_v7_merges_the_v1_histogram() {
    assert_eq!(V1_LEN, 7);
    let root_entry = V7Entry { size: 1000, objects: 30, versions: 31, kids: &["b"], compacted: false, szs: &[1, 2, 3, 4, 5, 6, 7] };
    let leaf_entry = V7Entry { size: 10, objects: 3, versions: 3, kids: &[], compacted: true, szs: &[0; V1_LEN] };
    let file = zstd_file(7, &cache_bytes(v7_entry(&root_entry), v7_entry(&leaf_entry)));
    let data_usage_cache = load(&file);
    assert_eq!(data_usage_cache.cache.len(), 2);
    let root = &data_usage_cache.cache["/"];
    assert_eq!((root.size, root.objects, root.versions), (1000, 30, 31));
    // Go mergeV1: the intervals common to both histograms are added; the V1 interval 1024B-1MB maps to the
    // new BETWEEN_1024B_AND_1_MB slot (index 5), the four sub-intervals of the new histogram stay empty
    assert_eq!(root.obj_sizes.0.to_vec(), vec![1, 0, 0, 0, 0, 2, 3, 4, 5, 6, 7]);
    assert!(data_usage_cache.cache["b"].compacted && !root.compacted);
}

#[test]
fn legacy_usage_cache_rejects_bad_input_without_panicking() {
    let good = zstd_file(2, &cache_bytes(tuple_v2_v3(1, 1, &["b"]), tuple_v2_v3(1, 1, &[])));
    // version 1 is deprecated, an unknown version is an error
    let mut data_usage_cache = DataUsageCache::default();
    assert!(data_usage_cache.deserialize(&mut &[1u8][..]).is_err());
    assert!(data_usage_cache.deserialize(&mut &[99u8, 1, 2, 3][..]).is_err());
    assert!(data_usage_cache.deserialize(&mut &[][..]).is_err());
    // wrong tuple size / wrong histogram length are msgp ArrayErrors
    let bad = zstd_file(2, &cache_bytes(cat(&[&arr(3), &msgp_uint(1), &msgp_uint(1), &children(&[])]), tuple_v2_v3(1, 1, &[])));
    assert!(DataUsageCache::default().deserialize(&mut &bad[..]).is_err());
    let bad_hist = zstd_file(2, &cache_bytes(cat(&[&arr(4), &msgp_uint(1), &msgp_uint(1), &hist(&[1, 2, 3]), &children(&[])]), tuple_v2_v3(1, 1, &[])));
    assert!(DataUsageCache::default().deserialize(&mut &bad_hist[..]).is_err());
    // every truncation of the good file, and every single byte flipped
    for cut in 0..good.len() {
        let _ = DataUsageCache::default().deserialize(&mut &good[..cut][..]);
    }
    for pos in 0..good.len() {
        let mut test_good = good.clone();
        test_good[pos] ^= 0xff;
        let _ = DataUsageCache::default().deserialize(&mut &test_good[..]);
    }
}

/// the delete marker as Go marshals it with a nil MetaSys: map of 2 {ID bin16, MTime int64}
pub(super) fn dm_bytes() -> Vec<u8> {
    cat(&[&map(2), &str_("ID"), &bin(&VID), &str_("MTime"), &i64_(MOD_NS)])
}

/// xlMetaV2DeleteMarker.Signature with an empty MetaSys: hashDeterministicBytes(empty) = 0x1bbc7e1dde654743,
/// xor xxh64(marshal without MetaSys), folded to 32 bits little endian
pub(super) fn dm_signature() -> [u8; 4] {
    let crc = 0x1bbc7e1dde654743u64 ^ xxhash_rust::xxh64::xxh64(&dm_bytes(), 0);
    ((crc ^ (crc >> 32)) as u32).to_le_bytes()
}

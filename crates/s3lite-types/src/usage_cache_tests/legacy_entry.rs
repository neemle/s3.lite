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
use crate::usage_cache_tests::entry_its::{entry, tiers};
use crate::usage_cache_tests::cache_file::{compressed, histogram, legacy_file, string_array, tuple_header, version_seven_root_entry};

#[test]
fn a_cache_of_version_seven_moves_its_size_histogram_to_the_current_intervals() {
    let entry_bytes = version_seven_root_entry();
    let mut tiered = msgp::append_map_header(Vec::new(), 2);
    tiered = msgp::append_string(tiered, "ats");
    tiered = AllTierStats { tiers: tiers("COLD", 3, 1, 1) }.marshal_msg(tiered);
    tiered = msgp::append_string(tiered, "zz");
    tiered = msgp::append_uint64(tiered, 1);

    let file = compressed(DATA_USAGE_CACHE_VER_V7, legacy_file("bucket", vec![("bucket", entry_bytes), ("bucket/leaf", tiered)]));
    let mut cache = DataUsageCache::default();
    cache.deserialize(&mut &file[..]).unwrap();
    let root = cache.find("bucket").unwrap();
    assert_eq!((root.size, root.objects, root.versions, root.compacted), (5, 1, 2, true));
    assert_eq!(root.delete_markers, 0, "the delete markers are counted again by the scanner");
    assert!(root.all_tier_stats.is_none());
    assert_eq!(root.obj_sizes.0.iter().sum::<u64>(), 28, "no object is lost by the migration");
    assert_eq!(root.obj_sizes.0[0], 1);
    assert!(root.obj_versions.0.iter().all(|count| *count == 0), "the versions histogram is not migrated");
    assert!(root.children.contains("bucket/leaf"));
    let leaf = cache.find("bucket/leaf").unwrap();
    assert!(leaf.all_tier_stats.is_none(), "the tier statistics of version 7 are skipped");
}

#[test]
fn a_legacy_entry_with_the_wrong_number_of_fields_is_refused() {
    let mut wrong = tuple_header(5);
    for _ in 0..5 {
        wrong = msgp::append_int64(wrong, 1);
    }
    let file = compressed(DATA_USAGE_CACHE_VER_V4, legacy_file("bucket", vec![("bucket", wrong)]));
    let error = DataUsageCache::default().deserialize(&mut &file[..]).unwrap_err();
    assert!(format!("{error:#}").contains("Cache/bucket"), "the error names the entry: {error:#}");

    let mut short_histogram = tuple_header(4);
    short_histogram.extend(string_array(&[]));
    short_histogram = msgp::append_int64(short_histogram, 1);
    short_histogram = msgp::append_uint64(short_histogram, 1);
    short_histogram.extend(histogram(&[1], 3));
    let file = compressed(DATA_USAGE_CACHE_VER_V4, legacy_file("bucket", vec![("bucket", short_histogram)]));
    assert!(DataUsageCache::default().deserialize(&mut &file[..]).is_err(), "a histogram has a fixed number of intervals");
}

#[test]
fn the_scanner_cycle_is_a_msgp_map() {
    let cycle = CurrentScannerCycle {
        current: 3,
        next: 4,
        started: Timestamp::from_secs_nanos(1_700_000_000, 0),
        cycle_completed: vec![Timestamp::from_secs_nanos(1_700_000_100, 0)],
    };
    let bytes = cycle.marshal_msg(Vec::new());
    assert!(cycle.msgsize() >= bytes.len(), "the size estimate is an upper bound");
    let mut read = CurrentScannerCycle::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((read.current, read.next, read.started, read.cycle_completed.len()), (3, 4, cycle.started, 1));
}

#[test]
fn the_histograms_ignore_what_has_no_interval() {
    let mut sizes = SizeHistogram::default();
    sizes.add(-1);
    assert_eq!(sizes.0.iter().sum::<u64>(), 0, "a negative size is not counted");
    let mut versions = VersionsHistogram::default();
    versions.add(0);
    versions.add(u64::MAX);
    assert_eq!(versions.to_map()["UNVERSIONED"], 1);
    assert_eq!(versions.0.iter().sum::<u64>(), 1, "a count beyond every interval is not counted");
}

#[test]
fn an_entry_that_writes_nil_tier_statistics_reads_back_without_them() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "ats");
    bytes = msgp::append_nil(bytes);
    bytes = msgp::append_string(bytes, "c");
    bytes = msgp::append_bool(bytes, true);
    let mut read = DataUsageEntry { all_tier_stats: Some(Box::new(AllTierStats::default())), ..Default::default() };
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert!(read.all_tier_stats.is_none() && read.compacted);

    let mut without = DataUsageEntry { all_tier_stats: Some(Box::new(AllTierStats::default())), ..Default::default() };
    without.unmarshal_msg(&msgp::append_map_header(Vec::new(), 0)).unwrap();
    assert!(without.all_tier_stats.is_none(), "an omitted field is cleared");
}

#[test]
fn a_cache_file_with_a_key_it_does_not_know_still_reads() {
    let mut payload = legacy_file("bucket", vec![]);
    payload[0] += 1;
    payload = msgp::append_string(payload, "Future");
    payload = msgp::append_uint64(payload, 1);
    let file = compressed(DATA_USAGE_CACHE_VER_V2, payload);
    let mut cache = DataUsageCache::default();
    cache.deserialize(&mut &file[..]).unwrap();
    assert_eq!(cache.info.name, "bucket");
}

pub(crate) fn busy_entry() -> DataUsageEntry {
    let mut busy = entry(1 << 20, 4);
    busy.children = ["bucket/a".to_string()].into_iter().collect(); // one child: the order of a set is not part of the bytes
    busy.delete_markers = 2;
    busy.compacted = true;
    busy.add_sizes(&SizeSummary { total_size: 3000, versions: 3, tiers: tiers("COLD", 9, 2, 1), ..Default::default() });
    busy
}

/// A legacy entry whose size (`broken` 0) or object count (`broken` 1) is nil instead of a number.
fn legacy_entry_with_a_broken_number(broken: usize, sizes: &[u8], none: &[u8]) -> Vec<u8> {
    let mut bytes = tuple_header(4);
    for position in 0..2 {
        bytes = if position == broken { msgp::append_nil(bytes) } else { msgp::append_int64(bytes, 5) };
    }
    bytes.extend(sizes);
    bytes.extend(none);
    bytes
}

#[test]
fn a_legacy_entry_whose_size_or_object_count_is_not_a_number_is_refused() {
    let sizes = histogram(&[1], DATA_USAGE_BUCKET_LEN);
    let none = string_array(&[]);
    for version in [DATA_USAGE_CACHE_VER_V2, DATA_USAGE_CACHE_VER_V3] {
        for broken in 0..2 {
            let bytes = legacy_entry_with_a_broken_number(broken, &sizes, &none);
            let file = compressed(version, legacy_file("bucket", vec![("bucket", bytes)]));
            let error = DataUsageCache::default().deserialize(&mut &file[..]).unwrap_err();
            assert!(format!("{error:#}").contains(if broken == 0 { "Size" } else { "Objects" }), "version {version}: {error:#}");
        }
    }
}

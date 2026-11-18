//! Golden test for the data-usage cache (DOS-83 M2.1): cmd/testdata/data-usage-v9 is a cache written by
//! the Go scanner (`dataUsageCache.serializeTo`: version byte + zstd + msgp, including the retired `hts`
//! key). Decoding must reproduce the Go scanner's expected cache (the sibling .json).
#[path = "../../../tests/golden_common/files.rs"]
mod golden_common;

use golden_common::{read, testdata};
use s3lite_types::reloc::usage_cache::*;

#[test]
fn golden_usage_cache_v9_decode() {
    let bin = read(&testdata("data-usage-v9").join("data-usage-v9.bin"));
    let mut cache = DataUsageCache::default();
    cache.deserialize(&mut &bin[..]).unwrap_or_else(|e| panic!("deserialize v9 cache: {:#}", e));
    assert_eq!(cache.info.name, "/");
    assert_eq!(cache.info.next_cycle, 42);
    assert!(cache.info.skip_healing);
    assert_eq!(cache.info.last_update.to_rfc3339(), "2026-09-15T00:00:00+00:00");
    assert_eq!(cache.cache.len(), 3);

    let root = &cache.cache["/"];
    assert_eq!(root.children.len(), 1);
    assert!(root.children.contains("v9-bucket"));
    assert!(!root.compacted);

    let b = &cache.cache["v9-bucket"];
    assert_eq!((b.size, b.objects, b.versions, b.delete_markers), (1234, 1, 1, 0));
    assert!(b.children.contains("v9-bucket/nested"));

    let n = &cache.cache["v9-bucket/nested"];
    assert_eq!((n.size, n.objects, n.versions, n.delete_markers), (73728, 2, 4, 2));
    assert!(n.compacted);
    let tiers = &n.all_tier_stats.as_ref().expect("tier stats").tiers;
    let cold = &tiers["COLD"];
    assert_eq!((cold.total_size, cold.num_versions, cold.num_objects), (65536, 1, 1));

    // Re-encoding must read back to the same cache (map order is Go-random, so compare decoded forms).
    let mut again = Vec::new();
    cache.serialize_to(&mut again).unwrap();
    let mut back = DataUsageCache::default();
    back.deserialize(&mut &again[..]).unwrap();
    assert_eq!(back.info.name, cache.info.name);
    assert_eq!(back.cache.len(), cache.cache.len());
    for (k, v) in cache.cache.iter() {
        let w = &back.cache[k];
        assert_eq!((w.size, w.objects, w.versions, w.delete_markers, w.compacted), (v.size, v.objects, v.versions, v.delete_markers, v.compacted));
        assert_eq!(w.children, v.children);
    }
}

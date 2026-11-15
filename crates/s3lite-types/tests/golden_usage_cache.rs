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
    let mut cache = dataUsageCache::default();
    cache.deserialize(&mut &bin[..]).unwrap_or_else(|e| panic!("deserialize v9 cache: {:#}", e));
    assert_eq!(cache.Info.Name, "/");
    assert_eq!(cache.Info.NextCycle, 42);
    assert!(cache.Info.SkipHealing);
    assert_eq!(cache.Info.LastUpdate.to_rfc3339(), "2026-09-15T00:00:00+00:00");
    assert_eq!(cache.Cache.len(), 3);

    let root = &cache.Cache["/"];
    assert_eq!(root.Children.len(), 1);
    assert!(root.Children.contains("v9-bucket"));
    assert!(!root.Compacted);

    let b = &cache.Cache["v9-bucket"];
    assert_eq!((b.Size, b.Objects, b.Versions, b.DeleteMarkers), (1234, 1, 1, 0));
    assert!(b.Children.contains("v9-bucket/nested"));

    let n = &cache.Cache["v9-bucket/nested"];
    assert_eq!((n.Size, n.Objects, n.Versions, n.DeleteMarkers), (73728, 2, 4, 2));
    assert!(n.Compacted);
    let tiers = &n.AllTierStats.as_ref().expect("tier stats").Tiers;
    let cold = &tiers["COLD"];
    assert_eq!((cold.TotalSize, cold.NumVersions, cold.NumObjects), (65536, 1, 1));

    // Re-encoding must read back to the same cache (map order is Go-random, so compare decoded forms).
    let mut again = Vec::new();
    cache.serializeTo(&mut again).unwrap();
    let mut back = dataUsageCache::default();
    back.deserialize(&mut &again[..]).unwrap();
    assert_eq!(back.Info.Name, cache.Info.Name);
    assert_eq!(back.Cache.len(), cache.Cache.len());
    for (k, v) in cache.Cache.iter() {
        let w = &back.Cache[k];
        assert_eq!((w.Size, w.Objects, w.Versions, w.DeleteMarkers, w.Compacted), (v.Size, v.Objects, v.Versions, v.DeleteMarkers, v.Compacted));
        assert_eq!(w.Children, v.Children);
    }
}

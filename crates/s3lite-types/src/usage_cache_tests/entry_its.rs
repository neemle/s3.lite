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

pub(super) fn entry(size: i64, objects: u64) -> DataUsageEntry {
    DataUsageEntry { size, objects, versions: objects, ..Default::default() }
}

pub(super) fn tiers(name: &str, total_size: u64, versions: i64, objects: i64) -> HashMap<String, TierStats> {
    HashMap::from([(name.to_string(), TierStats { total_size, num_versions: versions, num_objects: objects })])
}

fn summary(total_size: i64, versions: u64) -> SizeSummary {
    SizeSummary { total_size, versions, ..Default::default() }
}

/// bucket -> { a -> { x -> { y } }, b }: `bucket` holds nothing itself, `y` is the only object of the branch `a`.
pub(super) fn tree() -> DataUsageCache {
    let mut cache = DataUsageCache { info: DataUsageCacheInfo { name: "bucket".into(), ..Default::default() }, ..Default::default() };
    cache.replace("bucket", "", entry(0, 0));
    cache.replace("bucket/a", "bucket", entry(0, 0));
    cache.replace("bucket/b", "bucket", entry(20, 5));
    cache.replace("bucket/a/x", "bucket/a", entry(0, 0));
    cache.replace("bucket/a/x/y", "bucket/a/x", entry(7, 1));
    cache
}

pub(super) fn children(cache: &DataUsageCache, path: &str) -> Vec<String> {
    let mut found: Vec<String> = cache.find(path).unwrap().children.into_iter().collect();
    found.sort();
    found
}

pub(super) fn keys(cache: &DataUsageCache) -> Vec<String> {
    let mut found: Vec<String> = cache.cache.keys().cloned().collect();
    found.sort();
    found
}

// ---- hashes ----

#[test]
fn a_path_is_hashed_to_its_clean_form_without_the_outer_slashes() {
    assert_eq!(hash_path("/").key(), "/");
    assert_eq!(hash_path("bucket/a/").key(), "bucket/a");
    assert_eq!(hash_path("/bucket//a/./b/").key(), "bucket/a/b");
    assert_eq!(hash_path("").key(), ".", "an empty path is the current directory, as the Go path package has it");
    assert_eq!(hash_path("bucket/a").string(), "bucket/a");
}

#[test]
fn a_hash_picks_one_cycle_out_of_the_cycles() {
    let hash = hash_path("bucket/a");
    assert!(!hash.mod_(3, 0) && !hash.mod_alt(3, 0), "without cycles nothing is picked");
    assert!(hash.mod_(3, 1) && hash.mod_alt(3, 1), "with one cycle everything is");
    for cycles in [2, 4, 7] {
        let picked: Vec<u32> = (0..cycles).filter(|cycle| hash.mod_(*cycle, cycles)).collect();
        let picked_alt: Vec<u32> = (0..cycles).filter(|cycle| hash.mod_alt(*cycle, cycles)).collect();
        assert_eq!((picked.len(), picked_alt.len()), (1, 1), "exactly one cycle of {cycles}");
        assert!(hash.mod_(picked[0] + cycles, cycles), "the cycle number wraps around");
    }
    let differs = (0..64).any(|index| {
        let other = hash_path(&format!("bucket/{index}"));
        (0..8).any(|cycle| other.mod_(cycle, 8) != other.mod_alt(cycle, 8))
    });
    assert!(differs, "mod_alt is out of sync with mod_");
}

// ---- entries and tier statistics ----

#[test]
fn the_sizes_of_an_object_are_added_to_the_entry_and_its_histograms() {
    let mut usage = DataUsageEntry::default();
    usage.add_sizes(&summary(2048, 3));
    assert!(usage.all_tier_stats.is_none(), "no tier, no tier statistics");
    assert_eq!((usage.size, usage.versions, usage.delete_markers), (2048, 3, 0));
    assert_eq!(usage.obj_sizes.to_map()["BETWEEN_1024_B_AND_64_KB"], 1);
    assert_eq!(usage.obj_versions.to_map()["BETWEEN_2_AND_10"], 1);

    let mut with_tiers = SizeSummary { delete_markers: 2, tiers: tiers("COLD", 100, 1, 1), ..summary(10, 1) };
    usage.add_sizes(&with_tiers);
    with_tiers.total_size = 5;
    usage.add_sizes(&with_tiers);
    assert_eq!((usage.size, usage.versions, usage.delete_markers), (2063, 5, 4));
    let cold = &usage.all_tier_stats.as_ref().unwrap().tiers["COLD"];
    assert_eq!((cold.total_size, cold.num_versions, cold.num_objects), (200, 2, 2));
}

#[test]
fn entries_are_merged_without_their_children() {
    let mut first = entry(10, 1);
    first.children.insert("kept".into());
    first.delete_markers = 1;
    first.obj_sizes.add(10);
    first.obj_versions.add(1);
    let mut second = entry(5, 2);
    second.children.insert("dropped".into());
    second.obj_sizes.add(5);
    second.obj_versions.add(1);
    second.all_tier_stats = Some(Box::new(AllTierStats { tiers: tiers("COLD", 8, 1, 1) }));

    first.merge(second.clone());
    assert_eq!((first.size, first.objects, first.versions, first.delete_markers), (15, 3, 3, 1));
    assert_eq!(first.obj_sizes.0[0], 2);
    assert_eq!(first.obj_versions.0[1], 2);
    assert_eq!(first.children.len(), 1, "the children of the other entry are not merged");
    assert_eq!(first.all_tier_stats.as_ref().unwrap().tiers["COLD"].total_size, 8);

    first.merge(second.clone());
    assert_eq!(first.all_tier_stats.as_ref().unwrap().tiers["COLD"].total_size, 16, "tier statistics are added up");

    let mut empty_tiers = entry(0, 0);
    empty_tiers.all_tier_stats = Some(Box::new(AllTierStats::default()));
    let mut target = entry(0, 0);
    target.merge(empty_tiers);
    assert!(target.all_tier_stats.is_none(), "an entry with no tier does not make the target one");
}

#[test]
fn tier_statistics_add_up_clone_and_report() {
    let mut stats = new_all_tier_stats();
    stats.add_sizes(&tiers("COLD", 10, 2, 1));
    stats.add_sizes(&tiers("COLD", 5, 1, 1));
    stats.merge(&AllTierStats { tiers: tiers("WARM", 7, 3, 2) });
    assert_eq!(stats.tiers.len(), 2);
    assert_eq!(stats.tiers["COLD"].total_size, 15);

    let copy = stats.clone_();
    stats.tiers.get_mut("COLD").unwrap().total_size = 0;
    assert_eq!(copy.tiers["COLD"].total_size, 15, "the copy does not follow the original");

    let mut reported = HashMap::new();
    copy.populate_stats(&mut reported);
    assert_eq!((reported["COLD"].total_size, reported["COLD"].num_versions, reported["COLD"].num_objects), (15, 3, 2));
    assert_eq!(reported["WARM"].num_objects, 2);
    assert_eq!(TierStats::default().add(TierStats { total_size: 1, num_versions: 2, num_objects: 3 }).num_objects, 3);
}

#[test]
fn a_child_is_added_once_and_a_clone_shares_nothing() {
    let mut parent = entry(1, 1);
    let child = hash_path("bucket/a");
    parent.add_child(&child);
    parent.add_child(&child);
    assert_eq!(parent.children.len(), 1);

    parent.all_tier_stats = Some(Box::new(AllTierStats { tiers: tiers("COLD", 1, 1, 1) }));
    let mut copy = parent.clone_();
    copy.children.insert("other".into());
    copy.all_tier_stats.as_mut().unwrap().tiers.get_mut("COLD").unwrap().total_size = 9;
    assert_eq!(parent.children.len(), 1);
    assert_eq!(parent.all_tier_stats.as_ref().unwrap().tiers["COLD"].total_size, 1);
    assert_eq!(copy.size, 1);
    assert!(entry(1, 1).clone_().all_tier_stats.is_none());
}

// ---- cache tree ----

#[test]
fn an_entry_is_found_by_its_path_and_replaced_with_its_parent() {
    let mut cache = tree();
    assert_eq!(cache.find("bucket/b").unwrap().objects, 5);
    assert_eq!(cache.find("/bucket/b/").unwrap().objects, 5, "the path is hashed first");
    assert!(cache.find("bucket/missing").is_none());
    assert_eq!(children(&cache, "bucket"), ["bucket/a", "bucket/b"]);
    assert_eq!(cache.root().unwrap().children.len(), 2);

    cache.replace("bucket/b", "bucket", entry(1, 1));
    assert_eq!(children(&cache, "bucket"), ["bucket/a", "bucket/b"], "a known child is not added again");
    cache.replace("other/c", "other", entry(3, 3));
    assert_eq!(children(&cache, "other"), ["other/c"], "a missing parent is created");
    assert_eq!(cache.root_hash().key(), "bucket");

}

#[test]
fn entries_are_added_below_a_parent_hash_and_the_root_is_found() {
    let mut empty = DataUsageCache::default();
    empty.replace_hashed(&hash_path("a"), None, entry(1, 1));
    empty.replace_hashed(&hash_path("b"), Some(&hash_path("a")), entry(2, 2));
    assert_eq!(children(&empty, "a"), ["b"]);
    empty.replace_hashed(&hash_path("c"), Some(&hash_path("new")), entry(3, 3));
    assert_eq!(children(&empty, "new"), ["c"]);

    assert!(DataUsageCache::default().root().is_none());
}

#[test]
fn compaction_is_remembered_per_entry() {
    let mut cache = tree();
    let hash = hash_path("bucket/b");
    assert!(!cache.is_compacted(&hash));
    cache.cache.get_mut("bucket/b").unwrap().compacted = true;
    assert!(cache.is_compacted(&hash));
    assert!(!cache.is_compacted(&hash_path("bucket/missing")));
}

#[test]
fn the_children_of_an_entry_are_copied_out() {
    let cache = tree();
    let copy = cache.find_children_copy(&hash_path("bucket"));
    assert_eq!(copy.len(), 2);
    assert!(copy.contains("bucket/a"));
    assert!(cache.find_children_copy(&hash_path("bucket/missing")).is_empty());
}

#[test]
fn the_parent_of_an_entry_is_guessed_from_its_path_or_searched() {
    let mut cache = tree();
    assert_eq!(cache.search_parent(&hash_path("bucket/a/x")).unwrap().key(), "bucket/a");
    assert_eq!(cache.search_parent(&hash_path("bucket/a")).unwrap().key(), "bucket");
    assert!(cache.search_parent(&hash_path("bucket")).is_none(), "the root has no parent");

    // listed under a parent that is not the path's own parent
    cache.cache.get_mut("bucket/b").unwrap().children.insert("moved/entry".into());
    cache.replace("moved/entry", "", entry(1, 1));
    assert_eq!(cache.search_parent(&hash_path("moved/entry")).unwrap().key(), "bucket/b");
    // the guessed parent exists but does not list the entry
    cache.replace("bucket/b/unlisted", "", entry(1, 1));
    assert!(cache.search_parent(&hash_path("bucket/b/unlisted")).is_none());
}

#[test]
fn deleting_an_entry_removes_its_whole_branch_but_not_its_listing() {
    let mut cache = tree();
    cache.delete_recursive(&hash_path("bucket/a"));
    assert_eq!(keys(&cache), ["bucket", "bucket/b"]);
    assert!(children(&cache, "bucket").contains(&"bucket/a".to_string()), "the parent is not changed");
    cache.delete_recursive(&hash_path("bucket/missing"));
    assert_eq!(cache.cache.len(), 2);
}

#[test]
fn a_branch_is_copied_from_another_cache_with_its_parent() {
    let source = tree();
    let mut target = DataUsageCache::default();
    target.copy_with_children(&source, &hash_path("bucket/a"), Some(&hash_path("bucket")));
    assert_eq!(keys(&target), ["bucket", "bucket/a", "bucket/a/x", "bucket/a/x/y"]);
    assert_eq!(children(&target, "bucket"), ["bucket/a"]);
    assert_eq!(target.find("bucket/a/x/y").unwrap().size, 7);

    target.copy_with_children(&source, &hash_path("bucket/b"), None);
    assert!(target.find("bucket/b").is_some());
    assert_eq!(children(&target, "bucket"), ["bucket/a"], "without a parent the listing does not change");
    let before = target.cache.len();
    target.copy_with_children(&source, &hash_path("bucket/missing"), Some(&hash_path("bucket")));
    assert_eq!(target.cache.len(), before, "an entry that the source does not have is not copied");
}

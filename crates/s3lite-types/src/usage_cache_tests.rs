//! The data-usage cache the scanner keeps per bucket: entries and their tier statistics, the tree operations (replace,
//! copy, compact, flatten, merge) and the cache file with its older versions.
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
use s3lite_bucket_rules::domain::bucket_rules::replication;
use serde::Deserialize;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn entry(size: i64, objects: u64) -> DataUsageEntry {
    DataUsageEntry { size, objects, versions: objects, ..Default::default() }
}

fn tiers(name: &str, total_size: u64, versions: i64, objects: i64) -> HashMap<String, TierStats> {
    HashMap::from([(name.to_string(), TierStats { total_size, num_versions: versions, num_objects: objects })])
}

fn summary(total_size: i64, versions: u64) -> SizeSummary {
    SizeSummary { total_size, versions, ..Default::default() }
}

/// bucket -> { a -> { x -> { y } }, b }: `bucket` holds nothing itself, `y` is the only object of the branch `a`.
fn tree() -> DataUsageCache {
    let mut cache = DataUsageCache { info: DataUsageCacheInfo { name: "bucket".into(), ..Default::default() }, ..Default::default() };
    cache.replace("bucket", "", entry(0, 0));
    cache.replace("bucket/a", "bucket", entry(0, 0));
    cache.replace("bucket/b", "bucket", entry(20, 5));
    cache.replace("bucket/a/x", "bucket/a", entry(0, 0));
    cache.replace("bucket/a/x/y", "bucket/a/x", entry(7, 1));
    cache
}

fn children(cache: &DataUsageCache, path: &str) -> Vec<String> {
    let mut found: Vec<String> = cache.find(path).unwrap().children.into_iter().collect();
    found.sort();
    found
}

fn keys(cache: &DataUsageCache) -> Vec<String> {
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

#[test]
fn a_branch_that_lists_itself_is_not_followed_forever() {
    let mut source = tree();
    source.cache.get_mut("bucket/b").unwrap().children.insert("bucket/b".into());
    let mut target = DataUsageCache::default();
    target.copy_with_children(&source, &hash_path("bucket/b"), Some(&hash_path("bucket")));
    assert!(target.find("bucket/b").is_some());
    assert!(target.find("bucket").is_none(), "the copy stops at the loop before it links the parent");
}

#[test]
fn children_are_flattened_into_their_parent() {
    let cache = tree();
    let flat = cache.flatten(cache.root().unwrap());
    assert_eq!((flat.size, flat.objects), (27, 6));
    assert!(flat.children.is_empty());

    let by_child = cache.flatten_childrens(&cache.root().unwrap());
    assert_eq!(by_child.len(), 2);
    assert_eq!((by_child["bucket/a"].objects, by_child["bucket/a"].size), (1, 7));
    assert_eq!(by_child["bucket/b"].objects, 5);

    let mut dangling = entry(1, 1);
    dangling.children.insert("not/there".into());
    assert_eq!(cache.flatten(dangling.clone()).size, 1, "a child that is not in the cache counts for nothing");
    assert_eq!(cache.flatten_childrens(&dangling)["not/there"].size, 0);
}

#[test]
fn a_path_is_sized_as_a_flat_entry() {
    let cache = tree();
    assert!(cache.size_recursive("bucket/missing").is_none());
    assert_eq!(cache.size_recursive("bucket/b").unwrap().objects, 5);
    assert_eq!(cache.size_recursive("bucket/a").unwrap().objects, 1);
    assert_eq!(cache.size_recursive("bucket").unwrap().objects, 6);
    assert_eq!(cache.total_children_rec("bucket"), 4);
    assert_eq!(cache.total_children_rec("bucket/b"), 0);
    assert_eq!(cache.total_children_rec("bucket/missing"), 0);
}

#[test]
fn a_clone_of_a_cache_shares_nothing_with_it() {
    let cache = tree();
    let mut copy = cache.clone_();
    copy.cache.get_mut("bucket/b").unwrap().size = 1;
    copy.cache.get_mut("bucket").unwrap().children.clear();
    assert_eq!(cache.find("bucket/b").unwrap().size, 20);
    assert_eq!(children(&cache, "bucket").len(), 2);
    assert_eq!(copy.info.name, "bucket");
}

#[test]
fn caches_of_one_bucket_are_merged_at_the_root() {
    let mut first = tree();
    first.info.last_update = Timestamp::from_secs_nanos(100, 0);
    let mut second = tree();
    second.info.last_update = Timestamp::from_secs_nanos(200, 0);
    second.replace("bucket/c", "bucket", entry(3, 3));

    first.merge(second.clone());
    assert_eq!(first.info.last_update, Timestamp::from_secs_nanos(200, 0), "the newer update time wins");
    assert_eq!(children(&first, "bucket"), ["bucket/a", "bucket/b", "bucket/c"]);
    assert_eq!(first.find("bucket/b").unwrap().objects, 10);
    let merged_branch = first.find("bucket/a").unwrap();
    assert_eq!((merged_branch.objects, merged_branch.size), (1, 7), "the children of a child are flattened into it");
    assert_eq!(children(&first, "bucket/a"), ["bucket/a/x"], "and the child keeps its own listing");
    assert_eq!(first.find("bucket/b").unwrap().size, 40);
    assert_eq!(first.find("bucket/c").unwrap().objects, 3);
    assert_eq!(first.root().unwrap().objects, 0, "the counters of the root entry itself are not merged");

    let mut older = tree();
    older.info.last_update = Timestamp::from_secs_nanos(300, 0);
    older.merge(second);
    assert_eq!(older.info.last_update, Timestamp::from_secs_nanos(300, 0), "the older update time is dropped");
}

#[test]
fn merging_with_a_cache_that_has_no_root_changes_nothing_or_takes_the_other() {
    let mut empty = DataUsageCache::default();
    empty.merge(DataUsageCache::default());
    assert!(empty.cache.is_empty());

    let mut cache = tree();
    cache.merge(DataUsageCache::default());
    assert_eq!(cache.cache.len(), 5);

    let mut takes = DataUsageCache::default();
    takes.merge(tree());
    assert_eq!(keys(&takes), keys(&tree()));
    assert_eq!(takes.info.name, "bucket");
}

// ---- compaction ----

#[test]
fn compacting_does_nothing_for_what_is_unknown_compacted_or_small() {
    let mut cache = tree();
    let before = keys(&cache);
    cache.reduce_children_of(&hash_path("bucket/missing"), 1, true);
    cache.reduce_children_of(&hash_path("bucket"), 100, true);
    assert_eq!(keys(&cache), before, "fewer children than the limit stay as they are");
    cache.cache.get_mut("bucket").unwrap().compacted = true;
    cache.reduce_children_of(&hash_path("bucket"), 1, true);
    assert_eq!(keys(&cache), before, "a compacted entry stays as it is");
}

#[test]
fn too_many_direct_children_compact_the_entry_itself() {
    let mut cache = tree();
    cache.reduce_children_of(&hash_path("bucket"), 1, true);
    assert_eq!(keys(&cache), ["bucket"]);
    let root = cache.root().unwrap();
    assert!(root.compacted && root.children.is_empty());
    assert_eq!((root.size, root.objects), (27, 6));
}

#[test]
fn the_entries_with_the_fewest_objects_are_compacted_first() {
    let mut cache = tree();
    cache.reduce_children_of(&hash_path("bucket"), 3, false);
    // 4 children in all, 1 must go: `a` (1 object, 2 children below it) is the smallest, which is more than enough
    assert_eq!(keys(&cache), ["bucket", "bucket/a", "bucket/b"]);
    let compacted = cache.find("bucket/a").unwrap();
    assert!(compacted.compacted && compacted.children.is_empty());
    assert_eq!((compacted.size, compacted.objects), (7, 1));
    assert!(!cache.find("bucket").unwrap().compacted);
}

#[test]
fn a_branch_that_compaction_removed_is_skipped_and_the_entry_itself_may_stay() {
    // `a` and `x` hold the same one object: compacting `a` removes `x` from the candidates
    let mut keeps = tree();
    keeps.reduce_children_of(&hash_path("bucket"), 1, false);
    assert!(keeps.find("bucket/a").unwrap().compacted);
    assert!(keeps.find("bucket/a/x").is_none());
    assert!(!keeps.find("bucket").unwrap().compacted, "the root is not compacted without compact_self");
    assert_eq!(children(&keeps, "bucket"), ["bucket/a", "bucket/b"]);

    // `b` holds no object: the root ties with its chain and is compacted first when it may be
    let mut compacts = tree();
    compacts.replace("bucket/b", "bucket", entry(0, 0));
    compacts.reduce_children_of(&hash_path("bucket"), 2, true);
    assert_eq!(keys(&compacts), ["bucket"]);
    assert!(compacts.root().unwrap().compacted);

    let mut stays = tree();
    stays.replace("bucket/b", "bucket", entry(0, 0));
    stays.reduce_children_of(&hash_path("bucket"), 2, false);
    assert_eq!(keys(&stays).len(), 5, "the root that must not be compacted ends the work");
}

#[test]
fn a_child_that_is_listed_but_not_stored_counts_as_a_child_and_is_not_compacted() {
    let mut cache = tree();
    cache.cache.get_mut("bucket/a").unwrap().children.insert("bucket/a/ghost".into());
    assert_eq!(cache.total_children_rec("bucket"), 5);
    cache.reduce_children_of(&hash_path("bucket"), 4, false);
    assert!(cache.find("bucket/a").unwrap().compacted, "the ghost does not stop the compaction");
    assert!(cache.find("bucket/a").unwrap().children.is_empty());
}

#[test]
fn a_cache_that_is_over_the_limit_drops_its_abandoned_entries() {
    let mut cache = tree();
    cache.force_compact(10);
    assert_eq!(cache.cache.len(), 5, "a cache within the limit is left alone");

    cache.replace("lost/entry", "", entry(1, 1));
    cache.replace("lost", "", entry(1, 1));
    assert_eq!(cache.cache.len(), 7);
    cache.force_compact(6);
    assert_eq!(keys(&cache), ["bucket", "bucket/a", "bucket/a/x", "bucket/a/x/y", "bucket/b"], "what the root does not reach is removed");
}

#[test]
fn a_cache_without_its_root_is_not_compacted() {
    let mut cache = tree();
    cache.info.name = "another".into();
    cache.force_compact(1);
    assert_eq!(cache.cache.len(), 5);
}

#[test]
fn a_root_with_too_many_folders_is_compacted_into_one_entry() {
    let mut cache = DataUsageCache { info: DataUsageCacheInfo { name: "huge".into(), ..Default::default() }, ..Default::default() };
    let mut root = entry(1, 1);
    for index in 0..=DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS {
        root.children.insert(format!("huge/{index}"));
    }
    cache.replace("huge", "", root.clone());
    cache.replace("orphan", "", entry(1, 1));
    cache.force_compact(1);
    assert_eq!(keys(&cache), ["huge"]);
    let compacted = cache.root().unwrap();
    assert!(compacted.compacted && compacted.children.is_empty());

    let mut alone = DataUsageCache { info: DataUsageCacheInfo { name: "huge".into(), ..Default::default() }, ..Default::default() };
    alone.replace("huge", "", root);
    alone.replace("huge/0", "huge", entry(1, 1));
    alone.force_compact(1);
    assert_eq!(keys(&alone), ["huge"], "compacting the root is enough to be within the limit");
}

// ---- the replication config of a scan ----

#[test]
fn a_scan_replicates_only_with_a_config() {
    use s3lite_bucket_rules::internal::bucket::replication;
    let none = ReplicationConfig::default();
    assert!(none.empty());

    let xml = r#"<ReplicationConfiguration><Role>arn:minio:replication::id:target</Role><Rule><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:minio:replication::id:target</Bucket></Destination><Filter><Prefix>logs/</Prefix></Filter></Rule></ReplicationConfiguration>"#;
    let config = replication::parse_config(&mut xml.as_bytes()).unwrap();
    let configured = ReplicationConfig { config: Some(config), remotes: None };
    assert!(!configured.empty());
    let inside = replication::ObjectOpts { name: "logs/a".into(), ..Default::default() };
    let outside = replication::ObjectOpts { name: "data/a".into(), ..Default::default() };
    assert!(configured.replicate(&inside));
    assert!(!configured.replicate(&outside));
}

// ---- the cache file ----

fn bytes_of(cache: &DataUsageCache) -> Vec<u8> {
    let mut file = Vec::new();
    cache.serialize_to(&mut file).unwrap();
    file
}

fn full_cache() -> DataUsageCache {
    let mut cache = tree();
    cache.info.next_cycle = 7;
    cache.info.skip_healing = true;
    cache.info.last_update = Timestamp::from_secs_nanos(1_700_000_000, 5);
    let mut tiered = entry(9, 2);
    tiered.delete_markers = 1;
    tiered.compacted = true;
    tiered.all_tier_stats = Some(Box::new(AllTierStats { tiers: tiers("COLD", 4, 1, 1) }));
    cache.replace("bucket/b", "bucket", tiered);
    cache
}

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
fn compressed(version: u8, payload: Vec<u8>) -> Vec<u8> {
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
fn legacy_file(name: &str, entries: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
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

fn string_array(items: &[&str]) -> Vec<u8> {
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

fn histogram(counts_from_first: &[u64], length: usize) -> Vec<u8> {
    let mut counts = counts_from_first.to_vec();
    counts.resize(length, 0);
    uint_array(&counts)
}

fn tuple_header(fields: u32) -> Vec<u8> {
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
fn version_seven_root_entry() -> Vec<u8> {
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

fn busy_entry() -> DataUsageEntry {
    let mut busy = entry(1 << 20, 4);
    busy.children = ["bucket/a".to_string()].into_iter().collect(); // one child: the order of a set is not part of the bytes
    busy.delete_markers = 2;
    busy.compacted = true;
    busy.add_sizes(&SizeSummary { total_size: 3000, versions: 3, tiers: tiers("COLD", 9, 2, 1), ..Default::default() });
    busy
}

codec!(data_usage_entry_busy, DataUsageEntry, busy_entry());
codec!(data_usage_cache_busy, DataUsageCache, {
    let mut cache = DataUsageCache { info: full_cache().info, ..Default::default() };
    cache.replace("bucket", "", busy_entry());
    cache
});
codec!(tier_stats_busy, TierStats, TierStats { total_size: 1 << 40, num_versions: -3, num_objects: 7 });
codec!(all_tier_stats_busy, AllTierStats, AllTierStats { tiers: tiers("COLD", 1, 2, 3) });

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

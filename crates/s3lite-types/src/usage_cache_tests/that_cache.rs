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
use crate::usage_cache_tests::entry_its::{children, entry, keys, tiers, tree};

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

pub(super) fn bytes_of(cache: &DataUsageCache) -> Vec<u8> {
    let mut file = Vec::new();
    cache.serialize_to(&mut file).unwrap();
    file
}

pub(super) fn full_cache() -> DataUsageCache {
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

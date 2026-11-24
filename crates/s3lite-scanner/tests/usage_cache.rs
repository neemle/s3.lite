//! The admin usage of a data usage cache: the buckets the cache knows, the tiers they use, and what is left out.
use s3lite_scanner::{AllTierStats, DataUsageCache, DataUsageCacheUsage, DataUsageEntry};
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::usage_cache::TierStats;

fn bucket(name: &str) -> BucketInfo {
    BucketInfo { name: name.to_string(), ..Default::default() }
}

fn cache() -> DataUsageCache {
    let mut cache = DataUsageCache::default();
    let tiered = DataUsageEntry {
        size: 10,
        objects: 2,
        all_tier_stats: Some(Box::new(AllTierStats { tiers: [("COLD".to_string(), TierStats { total_size: 7, num_versions: 1, num_objects: 1, ..Default::default() })].into() })),
        ..Default::default()
    };
    cache.replace("root/tiered", "root", tiered);
    cache.replace("root/plain", "root", DataUsageEntry { size: 5, objects: 1, ..Default::default() });
    cache
}

#[test]
fn the_usage_of_a_cache_names_its_buckets_and_leaves_out_the_ones_it_does_not_know_or_that_use_no_tier() {
    let cache = cache();
    let buckets = [bucket("root/tiered"), bucket("root/plain"), bucket("root/unknown")];

    let usage = cache.dui("root", &buckets);

    assert_eq!(usage.buckets_count, 2);
    assert_eq!(usage.objects_total_count, 3);
    let mut names: Vec<&String> = usage.buckets_usage.keys().collect();
    names.sort();
    assert_eq!(names, ["root/plain", "root/tiered"]);
    assert_eq!(usage.tier_stats.expect("the tier of the first bucket").tiers["COLD"].total_size, 7);
}

#[test]
fn the_usage_of_a_path_that_is_not_in_the_cache_is_empty_and_buckets_without_tiers_have_no_tier_stats() {
    let cache = cache();
    assert_eq!(cache.dui("elsewhere", &[bucket("root/tiered")]).buckets_count, 0);
    assert!(cache.tiers_usage_info(&[bucket("root/plain"), bucket("root/unknown")]).is_none());
}

#[tokio::test]
async fn a_node_without_pools_has_no_prefix_usage() {
    let infra = s3lite_scanner::InfraState::default();
    let usage = s3lite_scanner::load_prefix_usage_from_backend(&infra, &tokio_util::sync::CancellationToken::new(), "bucket").await.unwrap();
    assert!(usage.is_empty());
}

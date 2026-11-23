use crate::cmd::{AllTierStats, DataUsageCache, new_all_tier_stats};
use s3lite_types::cmd::{
    BucketInfo, BucketUsageInfo, DataUsageInfo,
};
use std::collections::HashMap;

/// Conversions of a cache to the admin usage types.
pub trait DataUsageCacheUsage {
    fn dui(&self, path: &str, buckets: &[BucketInfo]) -> DataUsageInfo;
    fn tiers_usage_info(&self, buckets: &[BucketInfo]) -> Option<Box<AllTierStats>>;
    fn buckets_usage_info(&self, buckets: &[BucketInfo]) -> HashMap<String, BucketUsageInfo>;
}

impl DataUsageCacheUsage for DataUsageCache {
    // dui converts the flattened version of the path to admin_types.DataUsageInfo.
    // As a side effect d will be flattened, use a clone if this is not ok.
    fn dui(&self, path: &str, buckets: &[BucketInfo]) -> DataUsageInfo {
        let entry = self.find(path);
        if entry.is_none() {
            // No entry found, return empty.
            return DataUsageInfo::default();
        }
        let entry = entry.unwrap();
        let flat = self.flatten(entry.clone());
        
        DataUsageInfo {
            last_update: self.info.last_update,
            objects_total_count: flat.objects,
            versions_total_count: flat.versions,
            delete_markers_total_count: flat.delete_markers,
            objects_total_size: flat.size as u64,
            buckets_count: entry.children.len() as u64,
            buckets_usage: self.buckets_usage_info(buckets),
            tier_stats: self.tiers_usage_info(buckets),
            ..Default::default()
        }
    }

    fn tiers_usage_info(&self, buckets: &[BucketInfo]) -> Option<Box<AllTierStats>> {
        let mut destination = new_all_tier_stats();
        for bucket in buckets.iter() {
            let entry = self.find(&bucket.name);
            if entry.is_none() {
                continue;
            }
            let flat = self.flatten(entry.unwrap());
            if flat.all_tier_stats.is_none() {
                continue;
            }
            destination.merge(flat.all_tier_stats.as_ref().unwrap());
        }
        if destination.tiers.is_empty() {
            return None;
        }
        Some(destination)
    }

    // bucketsUsageInfo returns the buckets usage info as a map, with
    // key as bucket name
    fn buckets_usage_info(&self, buckets: &[BucketInfo]) -> HashMap<String, BucketUsageInfo> {
        let mut destination: HashMap<String, BucketUsageInfo> = HashMap::with_capacity(buckets.len());
        for bucket in buckets.iter() {
            let entry = self.find(&bucket.name);
            if entry.is_none() {
                continue;
            }
            let flat = self.flatten(entry.unwrap());
            let bui = BucketUsageInfo {
                size: flat.size as u64,
                versions_count: flat.versions,
                objects_count: flat.objects,
                delete_markers_count: flat.delete_markers,
                object_sizes_histogram: flat.obj_sizes.to_map(),
                object_versions_histogram: flat.obj_versions.to_map(),
                ..Default::default()
            };
            destination.insert(bucket.name.clone(), bui);
        }
        destination
    }
}

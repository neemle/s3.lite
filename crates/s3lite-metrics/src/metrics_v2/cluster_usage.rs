use std::collections::HashMap;
use s3lite_types::cmd::DataUsageInfo;
use crate::metrics_v2::cluster_metrics::add_histogram;

/// The totals over all buckets of a data usage scan.
#[derive(Default)]
pub struct ClusterUsage {
    pub size: u64,
    pub objects_count: u64,
    pub versions_count: u64,
    pub delete_markers_count: u64,
    pub buckets_count: u64,
    pub object_sizes_histogram: HashMap<String, u64>,
    pub object_versions_histogram: HashMap<String, u64>,
}

impl ClusterUsage {
pub fn of(data_usage_info: &DataUsageInfo) -> ClusterUsage {
        let mut totals = ClusterUsage { buckets_count: data_usage_info.buckets_usage.len() as u64, ..Default::default() };
        for usage in data_usage_info.buckets_usage.values() {
            totals.size += usage.size;
            totals.objects_count += usage.objects_count;
            totals.versions_count += usage.versions_count;
            totals.delete_markers_count += usage.delete_markers_count;
            add_histogram(&mut totals.object_sizes_histogram, &usage.object_sizes_histogram);
            add_histogram(&mut totals.object_versions_histogram, &usage.object_versions_histogram);
        }
        totals
    }
}

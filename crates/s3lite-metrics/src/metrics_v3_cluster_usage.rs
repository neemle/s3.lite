//! PORT OF go-src/cmd/metrics-v3-cluster-usage.go (182 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::BucketsState;
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_types::cmd::BucketUsageInfo;
use s3lite_service_core::cmd::ClusterUsage;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::get_bucket_quota_size;
use s3lite_service_core::cmd::metrics_log_if;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_time::Timestamp;

use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const USAGE_SINCE_LAST_UPDATE_SECONDS: &str = "since_last_update_seconds";
pub(crate) const USAGE_TOTAL_BYTES: &str = "total_bytes";
pub(crate) const USAGE_OBJECTS_COUNT: &str = "count";
pub(crate) const USAGE_VERSIONS_COUNT: &str = "versions_count";
pub(crate) const USAGE_DELETE_MARKERS_COUNT: &str = "delete_markers_count";
pub(crate) const USAGE_BUCKETS_COUNT: &str = "buckets_count";
pub(crate) const USAGE_SIZE_DISTRIBUTION: &str = "size_distribution";
pub(crate) const USAGE_VERSION_COUNT_DISTRIBUTION: &str = "version_count_distribution";

pub(crate) static USAGE_SINCE_LAST_UPDATE_SECONDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_SINCE_LAST_UPDATE_SECONDS, "Time since last update of usage metrics in seconds", &[])
});
pub(crate) static USAGE_TOTAL_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_TOTAL_BYTES, "Total cluster usage in bytes", &[])
});
pub(crate) static USAGE_OBJECTS_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_OBJECTS_COUNT, "Total cluster objects count", &[])
});
pub(crate) static USAGE_VERSIONS_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_VERSIONS_COUNT, "Total cluster object versions (including delete markers) count", &[])
});
pub(crate) static USAGE_DELETE_MARKERS_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_DELETE_MARKERS_COUNT, "Total cluster delete markers count", &[])
});
pub(crate) static USAGE_BUCKETS_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_BUCKETS_COUNT, "Total cluster buckets count", &[])
});
pub(crate) static USAGE_OBJECTS_DISTRIBUTION_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_SIZE_DISTRIBUTION, "Cluster object size distribution", &["range"])
});
pub(crate) static USAGE_VERSIONS_DISTRIBUTION_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_VERSION_COUNT_DISTRIBUTION, "Cluster object version count distribution", &["range"])
});

/// loadClusterUsageObjectMetrics - reads cluster usage metrics.
///
/// This is a `MetricsLoaderFn`.
pub(crate) fn load_cluster_usage_object_metrics(ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let Ok(data_usage_info) = cache.data_usage_info.get_value().inspect_err(|error| metrics_log_if(ctx, Some(error), &[])) else {
        return Ok(());
    };

    // data usage has not captured any data yet.
    if data_usage_info.last_update.is_zero() {
        return Ok(());
    }

    let totals = ClusterUsage::of(&data_usage_info);
    metrics.set(USAGE_SINCE_LAST_UPDATE_SECONDS, (Timestamp::now() - data_usage_info.last_update).to_std().unwrap_or_default().as_secs_f64(), &[]);
    metrics.set(USAGE_TOTAL_BYTES, totals.size as f64, &[]);
    metrics.set(USAGE_OBJECTS_COUNT, totals.objects_count as f64, &[]);
    metrics.set(USAGE_VERSIONS_COUNT, totals.versions_count as f64, &[]);
    metrics.set(USAGE_DELETE_MARKERS_COUNT, totals.delete_markers_count as f64, &[]);
    metrics.set(USAGE_BUCKETS_COUNT, totals.buckets_count as f64, &[]);
    for (range, count) in &totals.object_sizes_histogram {
        metrics.set(USAGE_SIZE_DISTRIBUTION, *count as f64, &["range", range]);
    }
    for (range, count) in &totals.object_versions_histogram {
        metrics.set(USAGE_VERSION_COUNT_DISTRIBUTION, *count as f64, &["range", range]);
    }

    Ok(())
}

pub(crate) const USAGE_BUCKET_QUOTA_TOTAL_BYTES: &str = "quota_total_bytes";

pub(crate) const USAGE_BUCKET_TOTAL_BYTES: &str = "total_bytes";
pub(crate) const USAGE_BUCKET_OBJECTS_COUNT: &str = "objects_count";
pub(crate) const USAGE_BUCKET_VERSIONS_COUNT: &str = "versions_count";
pub(crate) const USAGE_BUCKET_DELETE_MARKERS_COUNT: &str = "delete_markers_count";
pub(crate) const USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION: &str = "object_size_distribution";
pub(crate) const USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION: &str = "object_version_count_distribution";

pub(crate) static USAGE_BUCKET_TOTAL_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_BUCKET_TOTAL_BYTES, "Total bucket size in bytes", &["bucket"])
});
pub(crate) static USAGE_BUCKET_OBJECTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_BUCKET_OBJECTS_COUNT, "Total objects count in bucket", &["bucket"])
});
pub(crate) static USAGE_BUCKET_VERSIONS_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_BUCKET_VERSIONS_COUNT, "Total object versions (including delete markers) count in bucket", &["bucket"])
});
pub(crate) static USAGE_BUCKET_DELETE_MARKERS_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_BUCKET_DELETE_MARKERS_COUNT, "Total delete markers count in bucket", &["bucket"])
});

pub(crate) static USAGE_BUCKET_QUOTA_TOTAL_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_BUCKET_QUOTA_TOTAL_BYTES, "Total bucket quota in bytes", &["bucket"])
});

pub(crate) static USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION, "Bucket object size distribution", &["range", "bucket"])
});
pub(crate) static USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(
        USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION,
        "Bucket object version count distribution",
        &["range", "bucket"],
    )
});

/// Sets the usage metrics of one bucket.
fn set_bucket_usage_metrics(metrics: &mut MetricValues, bucket: &str, usage: &BucketUsageInfo, quota_size: u64) {
    let labels = ["bucket", bucket];
    metrics.set(USAGE_BUCKET_TOTAL_BYTES, usage.size as f64, &labels);
    metrics.set(USAGE_BUCKET_OBJECTS_COUNT, usage.objects_count as f64, &labels);
    metrics.set(USAGE_BUCKET_VERSIONS_COUNT, usage.versions_count as f64, &labels);
    metrics.set(USAGE_BUCKET_DELETE_MARKERS_COUNT, usage.delete_markers_count as f64, &labels);
    if quota_size > 0 {
        metrics.set(USAGE_BUCKET_QUOTA_TOTAL_BYTES, quota_size as f64, &labels);
    }
    for (range, count) in &usage.object_sizes_histogram {
        metrics.set(USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION, *count as f64, &["range", range, "bucket", bucket]);
    }
    for (range, count) in &usage.object_versions_histogram {
        metrics.set(USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION, *count as f64, &["range", range, "bucket", bucket]);
    }
}

/// loadClusterUsageBucketMetrics - `MetricsLoaderFn` to load bucket usage metrics.
pub(crate) fn load_cluster_usage_bucket_metrics(buckets: &BucketsState, ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let Ok(data_usage_info) = cache.data_usage_info.get_value().inspect_err(|error| metrics_log_if(ctx, Some(error), &[])) else {
        return Ok(());
    };

    // data usage has not been captured yet.
    if data_usage_info.last_update.is_zero() {
        return Ok(());
    }

    // NOTE: Go converts time.Duration (nanoseconds) straight to float64.
    metrics.set(USAGE_SINCE_LAST_UPDATE_SECONDS, (Timestamp::now() - data_usage_info.last_update).to_std().unwrap_or_default().as_nanos() as f64, &[]);

    for (bucket, usage) in &data_usage_info.buckets_usage {
        set_usage_of_bucket(ctx, metrics, (bucket, usage), s3lite_rt::block_on(buckets.bucket_quota_sys.get_value(ctx, bucket)));
    }
    Ok(())
}

/// Sets the usage metrics of a bucket given its quota; logs and goes on when the quota could not be retrieved.
fn set_usage_of_bucket(ctx: &Ctx, metrics: &mut MetricValues, (bucket, usage): (&str, &BucketUsageInfo), quota: Result<Option<Arc<admin_types::BucketQuota>>>) {
    match quota {
        // Log and continue if we are unable to retrieve metrics for this bucket.
        Err(error) => metrics_log_if(ctx, Some(&error), &[]),
        Ok(quota) => set_bucket_usage_metrics(metrics, bucket, usage, get_bucket_quota_size(quota.as_deref())),
    }
}

#[cfg(test)]
mod tests;

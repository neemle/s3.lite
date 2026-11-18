//! PORT OF go-src/cmd/metrics-v3-cluster-usage.go (182 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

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
pub(crate) fn load_cluster_usage_object_metrics(ctx: &Ctx, m: &mut MetricValues, c: &MetricsCache) -> Result<()> {
    let Ok(data_usage_info) = c.data_usage_info.get_value().inspect_err(|error| metrics_log_if(ctx, Some(error), &[])) else {
        return Ok(());
    };

    // data usage has not captured any data yet.
    if data_usage_info.last_update.is_zero() {
        return Ok(());
    }

    let mut cluster_size: u64 = 0;
    let mut cluster_buckets: u64 = 0;
    let mut cluster_objects_count: u64 = 0;
    let mut cluster_versions_count: u64 = 0;
    let mut cluster_delete_markers_count: u64 = 0;

    let mut cluster_object_sizes_histogram: HashMap<String, u64> = HashMap::new();
    let mut cluster_versions_histogram: HashMap<String, u64> = HashMap::new();
    for usage in data_usage_info.buckets_usage.values() {
        cluster_buckets += 1;
        cluster_size += usage.size;
        cluster_objects_count += usage.objects_count;
        cluster_versions_count += usage.versions_count;
        cluster_delete_markers_count += usage.delete_markers_count;
        for (k, v) in &usage.object_sizes_histogram {
            *cluster_object_sizes_histogram.entry(k.clone()).or_insert(0) += *v;
        }
        for (k, v) in &usage.object_versions_histogram {
            *cluster_versions_histogram.entry(k.clone()).or_insert(0) += *v;
        }
    }

    m.set(USAGE_SINCE_LAST_UPDATE_SECONDS, (Timestamp::now() - data_usage_info.last_update).to_std().unwrap_or_default().as_secs_f64(), &[]);
    m.set(USAGE_TOTAL_BYTES, cluster_size as f64, &[]);
    m.set(USAGE_OBJECTS_COUNT, cluster_objects_count as f64, &[]);
    m.set(USAGE_VERSIONS_COUNT, cluster_versions_count as f64, &[]);
    m.set(USAGE_DELETE_MARKERS_COUNT, cluster_delete_markers_count as f64, &[]);
    m.set(USAGE_BUCKETS_COUNT, cluster_buckets as f64, &[]);
    for (k, v) in &cluster_object_sizes_histogram {
        m.set(USAGE_SIZE_DISTRIBUTION, *v as f64, &["range", k]);
    }
    for (k, v) in &cluster_versions_histogram {
        m.set(USAGE_VERSION_COUNT_DISTRIBUTION, *v as f64, &["range", k]);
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

/// loadClusterUsageBucketMetrics - `MetricsLoaderFn` to load bucket usage metrics.
pub(crate) fn load_cluster_usage_bucket_metrics(app: &AppState, ctx: &Ctx, m: &mut MetricValues, c: &MetricsCache) -> Result<()> {
    let Ok(data_usage_info) = c.data_usage_info.get_value().inspect_err(|error| metrics_log_if(ctx, Some(error), &[])) else {
        return Ok(());
    };

    // data usage has not been captured yet.
    if data_usage_info.last_update.is_zero() {
        return Ok(());
    }

    // NOTE: Go converts time.Duration (nanoseconds) straight to float64.
    m.set(USAGE_SINCE_LAST_UPDATE_SECONDS, (Timestamp::now() - data_usage_info.last_update).to_std().unwrap_or_default().as_nanos() as f64, &[]);

    for (bucket, usage) in &data_usage_info.buckets_usage {
        let quota = match s3lite_rt::block_on(app.buckets.bucket_quota_sys.get_value(ctx, bucket)) {
            Err(error) => {
                // Log and continue if we are unable to retrieve metrics for this
                // bucket.
                metrics_log_if(ctx, Some(&error), &[]);
                continue;
            }
            Ok(q) => q,
        };

        m.set(USAGE_BUCKET_TOTAL_BYTES, usage.size as f64, &["bucket", bucket]);
        m.set(USAGE_BUCKET_OBJECTS_COUNT, usage.objects_count as f64, &["bucket", bucket]);
        m.set(USAGE_BUCKET_VERSIONS_COUNT, usage.versions_count as f64, &["bucket", bucket]);
        m.set(USAGE_BUCKET_DELETE_MARKERS_COUNT, usage.delete_markers_count as f64, &["bucket", bucket]);

        let quota_size = get_bucket_quota_size(quota.as_deref());
        if quota_size > 0 {
            m.set(USAGE_BUCKET_QUOTA_TOTAL_BYTES, quota_size as f64, &["bucket", bucket]);
        }

        for (k, v) in &usage.object_sizes_histogram {
            m.set(USAGE_BUCKET_OBJECT_SIZE_DISTRIBUTION, *v as f64, &["range", k, "bucket", bucket]);
        }
        for (k, v) in &usage.object_versions_histogram {
            m.set(USAGE_BUCKET_OBJECT_VERSION_COUNT_DISTRIBUTION, *v as f64, &["range", k, "bucket", bucket]);
        }
    }
    Ok(())
}

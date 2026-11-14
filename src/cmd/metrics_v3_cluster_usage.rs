//! PORT OF go-src/cmd/metrics-v3-cluster-usage.go (182 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::context::Context;
use std::sync::LazyLock;

pub const usageSinceLastUpdateSeconds: &str = "since_last_update_seconds";
pub const usageTotalBytes: &str = "total_bytes";
pub const usageObjectsCount: &str = "count";
pub const usageVersionsCount: &str = "versions_count";
pub const usageDeleteMarkersCount: &str = "delete_markers_count";
pub const usageBucketsCount: &str = "buckets_count";
pub const usageSizeDistribution: &str = "size_distribution";
pub const usageVersionCountDistribution: &str = "version_count_distribution";

pub static usageSinceLastUpdateSecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageSinceLastUpdateSeconds, "Time since last update of usage metrics in seconds", &[])
});
pub static usageTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageTotalBytes, "Total cluster usage in bytes", &[])
});
pub static usageObjectsCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageObjectsCount, "Total cluster objects count", &[])
});
pub static usageVersionsCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageVersionsCount, "Total cluster object versions (including delete markers) count", &[])
});
pub static usageDeleteMarkersCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageDeleteMarkersCount, "Total cluster delete markers count", &[])
});
pub static usageBucketsCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageBucketsCount, "Total cluster buckets count", &[])
});
pub static usageObjectsDistributionMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageSizeDistribution, "Cluster object size distribution", &["range"])
});
pub static usageVersionsDistributionMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageVersionCountDistribution, "Cluster object version count distribution", &["range"])
});

/// loadClusterUsageObjectMetrics - reads cluster usage metrics.
///
/// This is a `MetricsLoaderFn`.
pub fn loadClusterUsageObjectMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let dataUsageInfo = match c.dataUsageInfo.Get() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
            return Ok(());
        }
        Ok(d) => d,
    };

    // data usage has not captured any data yet.
    if dataUsageInfo.LastUpdate.IsZero() {
        return Ok(());
    }

    let mut clusterSize: u64 = 0;
    let mut clusterBuckets: u64 = 0;
    let mut clusterObjectsCount: u64 = 0;
    let mut clusterVersionsCount: u64 = 0;
    let mut clusterDeleteMarkersCount: u64 = 0;

    let mut clusterObjectSizesHistogram: HashMap<String, u64> = HashMap::new();
    let mut clusterVersionsHistogram: HashMap<String, u64> = HashMap::new();
    for (_, usage) in &dataUsageInfo.BucketsUsage {
        clusterBuckets += 1;
        clusterSize += usage.Size;
        clusterObjectsCount += usage.ObjectsCount;
        clusterVersionsCount += usage.VersionsCount;
        clusterDeleteMarkersCount += usage.DeleteMarkersCount;
        for (k, v) in &usage.ObjectSizesHistogram {
            *clusterObjectSizesHistogram.entry(k.clone()).or_insert(0) += *v;
        }
        for (k, v) in &usage.ObjectVersionsHistogram {
            *clusterVersionsHistogram.entry(k.clone()).or_insert(0) += *v;
        }
    }

    m.Set(usageSinceLastUpdateSeconds, (crate::domain::kernel::gotime::Now() - dataUsageInfo.LastUpdate).to_std().unwrap_or_default().as_secs_f64(), &[]);
    m.Set(usageTotalBytes, clusterSize as f64, &[]);
    m.Set(usageObjectsCount, clusterObjectsCount as f64, &[]);
    m.Set(usageVersionsCount, clusterVersionsCount as f64, &[]);
    m.Set(usageDeleteMarkersCount, clusterDeleteMarkersCount as f64, &[]);
    m.Set(usageBucketsCount, clusterBuckets as f64, &[]);
    for (k, v) in &clusterObjectSizesHistogram {
        m.Set(usageSizeDistribution, *v as f64, &["range", k]);
    }
    for (k, v) in &clusterVersionsHistogram {
        m.Set(usageVersionCountDistribution, *v as f64, &["range", k]);
    }

    Ok(())
}

pub const usageBucketQuotaTotalBytes: &str = "quota_total_bytes";

pub const usageBucketTotalBytes: &str = "total_bytes";
pub const usageBucketObjectsCount: &str = "objects_count";
pub const usageBucketVersionsCount: &str = "versions_count";
pub const usageBucketDeleteMarkersCount: &str = "delete_markers_count";
pub const usageBucketObjectSizeDistribution: &str = "object_size_distribution";
pub const usageBucketObjectVersionCountDistribution: &str = "object_version_count_distribution";

pub static usageBucketTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageBucketTotalBytes, "Total bucket size in bytes", &["bucket"])
});
pub static usageBucketObjectsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageBucketObjectsCount, "Total objects count in bucket", &["bucket"])
});
pub static usageBucketVersionsCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageBucketVersionsCount, "Total object versions (including delete markers) count in bucket", &["bucket"])
});
pub static usageBucketDeleteMarkersCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageBucketDeleteMarkersCount, "Total delete markers count in bucket", &["bucket"])
});

pub static usageBucketQuotaTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageBucketQuotaTotalBytes, "Total bucket quota in bytes", &["bucket"])
});

pub static usageBucketObjectSizeDistributionMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(usageBucketObjectSizeDistribution, "Bucket object size distribution", &["range", "bucket"])
});
pub static usageBucketObjectVersionCountDistributionMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(
        usageBucketObjectVersionCountDistribution,
        "Bucket object version count distribution",
        &["range", "bucket"],
    )
});

/// loadClusterUsageBucketMetrics - `MetricsLoaderFn` to load bucket usage metrics.
pub fn loadClusterUsageBucketMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let dataUsageInfo = match c.dataUsageInfo.Get() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
            return Ok(());
        }
        Ok(d) => d,
    };

    // data usage has not been captured yet.
    if dataUsageInfo.LastUpdate.IsZero() {
        return Ok(());
    }

    // NOTE: Go converts time.Duration (nanoseconds) straight to float64.
    m.Set(usageSinceLastUpdateSeconds, (crate::domain::kernel::gotime::Now() - dataUsageInfo.LastUpdate).to_std().unwrap_or_default().as_nanos() as f64, &[]);

    for (bucket, usage) in &dataUsageInfo.BucketsUsage {
        let quota = match crate::vendor::util::block_on(globalBucketQuotaSys.Get(ctx, bucket)) {
            Err(err) => {
                // Log and continue if we are unable to retrieve metrics for this
                // bucket.
                metricsLogIf(ctx, Some(&err), &[]);
                continue;
            }
            Ok(q) => q,
        };

        m.Set(usageBucketTotalBytes, usage.Size as f64, &["bucket", bucket]);
        m.Set(usageBucketObjectsCount, usage.ObjectsCount as f64, &["bucket", bucket]);
        m.Set(usageBucketVersionsCount, usage.VersionsCount as f64, &["bucket", bucket]);
        m.Set(usageBucketDeleteMarkersCount, usage.DeleteMarkersCount as f64, &["bucket", bucket]);

        let quotaSize = getBucketQuotaSize(quota.as_deref());
        if quotaSize > 0 {
            m.Set(usageBucketQuotaTotalBytes, quotaSize as f64, &["bucket", bucket]);
        }

        for (k, v) in &usage.ObjectSizesHistogram {
            m.Set(usageBucketObjectSizeDistribution, *v as f64, &["range", k, "bucket", bucket]);
        }
        for (k, v) in &usage.ObjectVersionsHistogram {
            m.Set(usageBucketObjectVersionCountDistribution, *v as f64, &["range", k, "bucket", bucket]);
        }
    }
    Ok(())
}

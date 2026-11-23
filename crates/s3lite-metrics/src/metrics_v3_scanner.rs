//! PORT OF go-src/cmd/metrics-v3-scanner.go (66 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::ScannerState;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::ScannerMetric::ScannerMetricApplyVersion;
use s3lite_service_core::cmd::ScannerMetric::ScannerMetricScanBucketDrive;
use s3lite_service_core::cmd::ScannerMetric::ScannerMetricScanFolder;
use s3lite_service_core::cmd::ScannerMetric::ScannerMetricScanObject;
use s3lite_service_core::cmd::metrics_log_if;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_time::Timestamp;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const SCANNER_BUCKET_SCANS_FINISHED: &str = "bucket_scans_finished";
pub(crate) const SCANNER_BUCKET_SCANS_STARTED: &str = "bucket_scans_started";
pub(crate) const SCANNER_DIRECTORIES_SCANNED: &str = "directories_scanned";
pub(crate) const SCANNER_OBJECTS_SCANNED: &str = "objects_scanned";
pub(crate) const SCANNER_VERSIONS_SCANNED: &str = "versions_scanned";
pub(crate) const SCANNER_LAST_ACTIVITY_SECONDS: &str = "last_activity_seconds";

pub(crate) static SCANNER_BUCKET_SCANS_FINISHED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(SCANNER_BUCKET_SCANS_FINISHED, "Total number of bucket scans finished since server start", &[])
});
pub(crate) static SCANNER_BUCKET_SCANS_STARTED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(SCANNER_BUCKET_SCANS_STARTED, "Total number of bucket scans started since server start", &[])
});
pub(crate) static SCANNER_DIRECTORIES_SCANNED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(SCANNER_DIRECTORIES_SCANNED, "Total number of directories scanned since server start", &[])
});
pub(crate) static SCANNER_OBJECTS_SCANNED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(SCANNER_OBJECTS_SCANNED, "Total number of unique objects scanned since server start", &[])
});
pub(crate) static SCANNER_VERSIONS_SCANNED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(SCANNER_VERSIONS_SCANNED, "Total number of object versions scanned since server start", &[])
});
pub(crate) static SCANNER_LAST_ACTIVITY_SECONDS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(SCANNER_LAST_ACTIVITY_SECONDS, "Time elapsed (in seconds) since last scan activity.", &[])
});

/// loadClusterScannerMetrics - `MetricsLoaderFn` for cluster webhook
/// such as failed objects and directories scanned.
pub(crate) fn load_cluster_scanner_metrics(scanner: &ScannerState, ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    metrics.set(SCANNER_BUCKET_SCANS_FINISHED, scanner.scanner_metrics.lifetime(ScannerMetricScanBucketDrive) as f64, &[]);
    metrics.set(
        SCANNER_BUCKET_SCANS_STARTED,
        (scanner.scanner_metrics.lifetime(ScannerMetricScanBucketDrive) + scanner.scanner_metrics.active_drives() as u64) as f64,
        &[],
    );
    metrics.set(SCANNER_DIRECTORIES_SCANNED, scanner.scanner_metrics.lifetime(ScannerMetricScanFolder) as f64, &[]);
    metrics.set(SCANNER_OBJECTS_SCANNED, scanner.scanner_metrics.lifetime(ScannerMetricScanObject) as f64, &[]);
    metrics.set(SCANNER_VERSIONS_SCANNED, scanner.scanner_metrics.lifetime(ScannerMetricApplyVersion) as f64, &[]);

    if let Ok(dui) = cache.data_usage_info.get_value().inspect_err(|error| metrics_log_if(ctx, Some(error), &[])) {
        metrics.set(SCANNER_LAST_ACTIVITY_SECONDS, (Timestamp::now() - dui.last_update).to_std().unwrap_or_default().as_secs_f64(), &[]);
    }

    Ok(())
}

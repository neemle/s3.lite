//! PORT OF go-src/cmd/metrics-v3-scanner.go (66 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const scannerBucketScansFinished: &str = "bucket_scans_finished";
pub(crate) const scannerBucketScansStarted: &str = "bucket_scans_started";
pub(crate) const scannerDirectoriesScanned: &str = "directories_scanned";
pub(crate) const scannerObjectsScanned: &str = "objects_scanned";
pub(crate) const scannerVersionsScanned: &str = "versions_scanned";
pub(crate) const scannerLastActivitySeconds: &str = "last_activity_seconds";

pub(crate) static scannerBucketScansFinishedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerBucketScansFinished, "Total number of bucket scans finished since server start", &[])
});
pub(crate) static scannerBucketScansStartedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerBucketScansStarted, "Total number of bucket scans started since server start", &[])
});
pub(crate) static scannerDirectoriesScannedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerDirectoriesScanned, "Total number of directories scanned since server start", &[])
});
pub(crate) static scannerObjectsScannedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerObjectsScanned, "Total number of unique objects scanned since server start", &[])
});
pub(crate) static scannerVersionsScannedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerVersionsScanned, "Total number of object versions scanned since server start", &[])
});
pub(crate) static scannerLastActivitySecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(scannerLastActivitySeconds, "Time elapsed (in seconds) since last scan activity.", &[])
});

/// loadClusterScannerMetrics - `MetricsLoaderFn` for cluster webhook
/// such as failed objects and directories scanned.
pub(crate) fn loadClusterScannerMetrics(app: &AppState, ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    m.Set(scannerBucketScansFinished, app.scanner.scanner_metrics.lifetime(scannerMetricScanBucketDrive) as f64, &[]);
    m.Set(
        scannerBucketScansStarted,
        (app.scanner.scanner_metrics.lifetime(scannerMetricScanBucketDrive) + app.scanner.scanner_metrics.activeDrives() as u64) as f64,
        &[],
    );
    m.Set(scannerDirectoriesScanned, app.scanner.scanner_metrics.lifetime(scannerMetricScanFolder) as f64, &[]);
    m.Set(scannerObjectsScanned, app.scanner.scanner_metrics.lifetime(scannerMetricScanObject) as f64, &[]);
    m.Set(scannerVersionsScanned, app.scanner.scanner_metrics.lifetime(scannerMetricApplyVersion) as f64, &[]);

    if let Ok(dui) = c.dataUsageInfo.Get().inspect_err(|err| metricsLogIf(ctx, Some(err), &[])) {
        m.Set(scannerLastActivitySeconds, (Timestamp::now() - dui.LastUpdate).to_std().unwrap_or_default().as_secs_f64(), &[]);
    }

    Ok(())
}

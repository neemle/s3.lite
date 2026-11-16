//! PORT OF go-src/cmd/metrics-v3-scanner.go (66 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub const scannerBucketScansFinished: &str = "bucket_scans_finished";
pub const scannerBucketScansStarted: &str = "bucket_scans_started";
pub const scannerDirectoriesScanned: &str = "directories_scanned";
pub const scannerObjectsScanned: &str = "objects_scanned";
pub const scannerVersionsScanned: &str = "versions_scanned";
pub const scannerLastActivitySeconds: &str = "last_activity_seconds";

pub static scannerBucketScansFinishedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerBucketScansFinished, "Total number of bucket scans finished since server start", &[])
});
pub static scannerBucketScansStartedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerBucketScansStarted, "Total number of bucket scans started since server start", &[])
});
pub static scannerDirectoriesScannedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerDirectoriesScanned, "Total number of directories scanned since server start", &[])
});
pub static scannerObjectsScannedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerObjectsScanned, "Total number of unique objects scanned since server start", &[])
});
pub static scannerVersionsScannedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(scannerVersionsScanned, "Total number of object versions scanned since server start", &[])
});
pub static scannerLastActivitySecondsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(scannerLastActivitySeconds, "Time elapsed (in seconds) since last scan activity.", &[])
});

/// loadClusterScannerMetrics - `MetricsLoaderFn` for cluster webhook
/// such as failed objects and directories scanned.
pub fn loadClusterScannerMetrics(app: &AppState, ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    m.Set(scannerBucketScansFinished, app.scanner.scanner_metrics.lifetime(scannerMetricScanBucketDrive) as f64, &[]);
    m.Set(
        scannerBucketScansStarted,
        (app.scanner.scanner_metrics.lifetime(scannerMetricScanBucketDrive) + app.scanner.scanner_metrics.activeDrives() as u64) as f64,
        &[],
    );
    m.Set(scannerDirectoriesScanned, app.scanner.scanner_metrics.lifetime(scannerMetricScanFolder) as f64, &[]);
    m.Set(scannerObjectsScanned, app.scanner.scanner_metrics.lifetime(scannerMetricScanObject) as f64, &[]);
    m.Set(scannerVersionsScanned, app.scanner.scanner_metrics.lifetime(scannerMetricApplyVersion) as f64, &[]);

    match c.dataUsageInfo.Get() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
        }
        Ok(dui) => {
            m.Set(scannerLastActivitySeconds, (Timestamp::now() - dui.LastUpdate).to_std().unwrap_or_default().as_secs_f64(), &[]);
        }
    }

    Ok(())
}

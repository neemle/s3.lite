//! PORT OF go-src/cmd/metrics-v3-system-drive.go (234 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::admin_types;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

// label constants
pub(crate) const driveL: &str = "drive";
pub(crate) const poolIndexL: &str = "pool_index";
pub(crate) const setIndexL: &str = "set_index";
pub(crate) const driveIndexL: &str = "drive_index";

pub(crate) const apiL: &str = "api";

pub(crate) const sectorSize: u64 = 512;
pub const kib: f64 = (1 << 10) as f64;

pub(crate) const driveHealthOffline: f64 = 0.0;
pub(crate) const driveHealthOnline: f64 = 1.0;
pub(crate) const driveHealthHealing: f64 = 2.0;

pub(crate) static allDriveLabels: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![driveL, poolIndexL, setIndexL, driveIndexL]);

pub(crate) const driveUsedBytes: &str = "used_bytes";
pub(crate) const driveFreeBytes: &str = "free_bytes";
pub(crate) const driveTotalBytes: &str = "total_bytes";
pub(crate) const driveUsedInodes: &str = "used_inodes";
pub(crate) const driveFreeInodes: &str = "free_inodes";
pub(crate) const driveTotalInodes: &str = "total_inodes";
pub(crate) const driveTimeoutErrorsTotal: &str = "timeout_errors_total";
pub(crate) const driveIOErrorsTotal: &str = "io_errors_total";
pub(crate) const driveAvailabilityErrorsTotal: &str = "availability_errors_total";
pub(crate) const driveWaitingIO: &str = "waiting_io";
pub(crate) const driveAPILatencyMicros: &str = "api_latency_micros";
pub(crate) const driveHealth: &str = "health";

pub(crate) const driveOfflineCount: &str = "offline_count";
pub(crate) const driveOnlineCount: &str = "online_count";
pub(crate) const driveCount: &str = "count";

// iostat related
pub(crate) const driveReadsPerSec: &str = "reads_per_sec";
pub(crate) const driveReadsKBPerSec: &str = "reads_kb_per_sec";
pub(crate) const driveReadsAwait: &str = "reads_await";
pub(crate) const driveWritesPerSec: &str = "writes_per_sec";
pub(crate) const driveWritesKBPerSec: &str = "writes_kb_per_sec";
pub(crate) const driveWritesAwait: &str = "writes_await";
pub(crate) const drivePercUtil: &str = "perc_util";

pub(crate) static driveUsedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveUsedBytes, "Total storage used on a drive in bytes", &allDriveLabels)
});
pub(crate) static driveFreeBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveFreeBytes, "Total storage free on a drive in bytes", &allDriveLabels)
});
pub(crate) static driveTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveTotalBytes, "Total storage available on a drive in bytes", &allDriveLabels)
});
pub(crate) static driveUsedInodesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveUsedInodes, "Total used inodes on a drive", &allDriveLabels)
});
pub(crate) static driveFreeInodesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveFreeInodes, "Total free inodes on a drive", &allDriveLabels)
});
pub(crate) static driveTotalInodesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveTotalInodes, "Total inodes available on a drive", &allDriveLabels)
});
pub(crate) static driveTimeoutErrorsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(driveTimeoutErrorsTotal, "Total timeout errors on a drive", &allDriveLabels)
});
pub(crate) static driveIOErrorsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(driveIOErrorsTotal, "Total I/O errors on a drive", &allDriveLabels)
});
pub(crate) static driveAvailabilityErrorsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(driveAvailabilityErrorsTotal, "Total availability errors (I/O errors, timeouts) on a drive", &allDriveLabels)
});
pub(crate) static driveWaitingIOMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveWaitingIO, "Total waiting I/O operations on a drive", &allDriveLabels)
});
pub(crate) static driveAPILatencyMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    let mut l: Vec<&str> = allDriveLabels.clone();
    l.push(apiL);
    NewGaugeMD(driveAPILatencyMicros, "Average last minute latency in µs for drive API storage operations", &l)
});
pub(crate) static driveHealthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveHealth, "Drive health (0 = offline, 1 = healthy, 2 = healing)", &allDriveLabels)
});

pub(crate) static driveOfflineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(driveOfflineCount, "Count of offline drives", &[]));
pub(crate) static driveOnlineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(driveOnlineCount, "Count of online drives", &[]));
pub(crate) static driveCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(driveCount, "Count of all drives", &[]));

// iostat related
pub(crate) static driveReadsPerSecMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveReadsPerSec, "Reads per second on a drive", &allDriveLabels)
});
pub(crate) static driveReadsKBPerSecMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveReadsKBPerSec, "Kilobytes read per second on a drive", &allDriveLabels)
});
pub(crate) static driveReadsAwaitMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveReadsAwait, "Average time for read requests served on a drive", &allDriveLabels)
});
pub(crate) static driveWritesPerSecMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveWritesPerSec, "Writes per second on a drive", &allDriveLabels)
});
pub(crate) static driveWritesKBPerSecMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveWritesKBPerSec, "Kilobytes written per second on a drive", &allDriveLabels)
});
pub(crate) static driveWritesAwaitMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(driveWritesAwait, "Average time for write requests served on a drive", &allDriveLabels)
});
pub(crate) static drivePercUtilMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(drivePercUtil, "Percentage of time the disk was busy", &allDriveLabels)
});

pub(crate) fn getCurrentDriveIOStats(app: &AppState) -> HashMap<String, admin_types::DiskIOStats> {
    let types = admin_types::MetricsDisk;
    let driveRealtimeMetrics = s3lite_rt::block_on(collectLocalMetrics(
        app,
        types,
        &collectMetricsOpts {
            hosts: HashSet::from([app.rt.local_node_name.read().clone()]),
            ..Default::default()
        },
    ));

    let mut stats: HashMap<String, admin_types::DiskIOStats> = HashMap::new();
    for (d, m) in &driveRealtimeMetrics.RealtimeMetrics.ByDisk {
        stats.insert(d.clone(), m.IOStats.clone());
    }
    stats
}

impl MetricValues {
    pub(crate) fn setDriveBasicMetrics(&mut self, drive: &admin_types::Disk, labels: &[&str]) {
        self.Set(driveUsedBytes, drive.UsedSpace as f64, labels);
        self.Set(driveFreeBytes, drive.AvailableSpace as f64, labels);
        self.Set(driveTotalBytes, drive.TotalSpace as f64, labels);
        self.Set(driveUsedInodes, drive.UsedInodes as f64, labels);
        self.Set(driveFreeInodes, drive.FreeInodes as f64, labels);
        self.Set(driveTotalInodes, (drive.UsedInodes + drive.FreeInodes) as f64, labels);

        let health: f64;
        match drive.Healing {
            true => {
                health = driveHealthHealing;
            }
            false => {
                if drive.State == "ok" {
                    health = driveHealthOnline;
                } else {
                    health = driveHealthOffline;
                }
            }
        }
        self.Set(driveHealth, health, labels);
    }

    pub(crate) fn setDriveAPIMetrics(&mut self, disk: &admin_types::Disk, labels: &[&str]) {
        let Some(metrics) = &disk.Metrics else { return };

        self.Set(driveTimeoutErrorsTotal, metrics.TotalErrorsTimeout as f64, labels);
        self.Set(driveIOErrorsTotal, (metrics.TotalErrorsAvailability - metrics.TotalErrorsTimeout) as f64, labels);
        self.Set(driveAvailabilityErrorsTotal, metrics.TotalErrorsAvailability as f64, labels);
        self.Set(driveWaitingIO, metrics.TotalWaiting as f64, labels);

        // Append the api label for the drive API latencies.
        let mut labels: Vec<String> = labels.iter().map(std::string::ToString::to_string).collect();
        labels.push("api".to_string());
        labels.push("".to_string());
        let lastIdx = labels.len() - 1;
        for (apiName, latency) in &metrics.LastMinute {
            labels[lastIdx] = "storage.".to_string() + apiName;
            let l: Vec<&str> = labels.iter().map(std::string::String::as_str).collect();
            self.Set(driveAPILatencyMicros, latency.Avg().as_micros() as f64, &l);
        }
    }

    pub(crate) fn setDriveIOStatMetrics(&mut self, ioStats: &driveIOStatMetrics, labels: &[&str]) {
        self.Set(driveReadsPerSec, ioStats.readsPerSec, labels);
        self.Set(driveReadsKBPerSec, ioStats.readsKBPerSec, labels);
        if ioStats.readsPerSec > 0.0 {
            self.Set(driveReadsAwait, ioStats.readsAwait, labels);
        }

        self.Set(driveWritesPerSec, ioStats.writesPerSec, labels);
        self.Set(driveWritesKBPerSec, ioStats.writesKBPerSec, labels);
        if ioStats.writesPerSec > 0.0 {
            self.Set(driveWritesAwait, ioStats.writesAwait, labels);
        }

        self.Set(drivePercUtil, ioStats.percUtil, labels);
    }
}

/// loadDriveMetrics - `MetricsLoaderFn` for node drive metrics.
pub(crate) fn loadDriveMetrics(ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let Ok(driveMetrics) = c.driveMetrics.Get().inspect_err(|err| metricsLogIf(ctx, Some(err), &[])) else {
        return Ok(());
    };

    for disk in &driveMetrics.storageInfo.Disks {
        let poolIndex = disk.PoolIndex.to_string();
        let setIndex = disk.SetIndex.to_string();
        let diskIndex = disk.DiskIndex.to_string();
        let labels: Vec<&str> = vec![
            driveL, &disk.DrivePath,
            poolIndexL, &poolIndex,
            setIndexL, &setIndex,
            driveIndexL, &diskIndex,
        ];

        m.setDriveBasicMetrics(disk, &labels);
        if let Some(dm) = driveMetrics.ioStats.get(&disk.DrivePath) {
            m.setDriveIOStatMetrics(dm, &labels);
        }
        m.setDriveAPIMetrics(disk, &labels);
    }

    m.Set(driveOfflineCount, driveMetrics.offlineDrives as f64, &[]);
    m.Set(driveOnlineCount, driveMetrics.onlineDrives as f64, &[]);
    m.Set(driveCount, driveMetrics.totalDrives as f64, &[]);

    Ok(())
}

//! PORT OF go-src/cmd/metrics-v3-system-drive.go (234 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::admin_types;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

// label constants
pub(crate) const DRIVE_L: &str = "drive";
pub(crate) const POOL_INDEX_L: &str = "pool_index";
pub(crate) const SET_INDEX_L: &str = "set_index";
pub(crate) const DRIVE_INDEX_L: &str = "drive_index";

pub(crate) const API_L: &str = "api";

pub(crate) const SECTOR_SIZE: u64 = 512;
pub(crate) const KIB: f64 = (1 << 10) as f64;

pub(crate) const DRIVE_HEALTH_OFFLINE: f64 = 0.0;
pub(crate) const DRIVE_HEALTH_ONLINE: f64 = 1.0;
pub(crate) const DRIVE_HEALTH_HEALING: f64 = 2.0;

pub(crate) static ALL_DRIVE_LABELS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![DRIVE_L, POOL_INDEX_L, SET_INDEX_L, DRIVE_INDEX_L]);

pub(crate) const DRIVE_USED_BYTES: &str = "used_bytes";
pub(crate) const DRIVE_FREE_BYTES: &str = "free_bytes";
pub(crate) const DRIVE_TOTAL_BYTES: &str = "total_bytes";
pub(crate) const DRIVE_USED_INODES: &str = "used_inodes";
pub(crate) const DRIVE_FREE_INODES: &str = "free_inodes";
pub(crate) const DRIVE_TOTAL_INODES: &str = "total_inodes";
pub(crate) const DRIVE_TIMEOUT_ERRORS_TOTAL: &str = "timeout_errors_total";
pub(crate) const DRIVE_IO_ERRORS_TOTAL: &str = "io_errors_total";
pub(crate) const DRIVE_AVAILABILITY_ERRORS_TOTAL: &str = "availability_errors_total";
pub(crate) const DRIVE_WAITING_IO: &str = "waiting_io";
pub(crate) const DRIVE_API_LATENCY_MICROS: &str = "api_latency_micros";
pub(crate) const DRIVE_HEALTH: &str = "health";

pub(crate) const DRIVE_OFFLINE_COUNT: &str = "offline_count";
pub(crate) const DRIVE_ONLINE_COUNT: &str = "online_count";
pub(crate) const DRIVE_COUNT: &str = "count";

// iostat related
pub(crate) const DRIVE_READS_PER_SEC: &str = "reads_per_sec";
pub(crate) const DRIVE_READS_KB_PER_SEC: &str = "reads_kb_per_sec";
pub(crate) const DRIVE_READS_AWAIT: &str = "reads_await";
pub(crate) const DRIVE_WRITES_PER_SEC: &str = "writes_per_sec";
pub(crate) const DRIVE_WRITES_KB_PER_SEC: &str = "writes_kb_per_sec";
pub(crate) const DRIVE_WRITES_AWAIT: &str = "writes_await";
pub(crate) const DRIVE_PERC_UTIL: &str = "perc_util";

pub(crate) static DRIVE_USED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_USED_BYTES, "Total storage used on a drive in bytes", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_FREE_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_FREE_BYTES, "Total storage free on a drive in bytes", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_TOTAL_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_TOTAL_BYTES, "Total storage available on a drive in bytes", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_USED_INODES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_USED_INODES, "Total used inodes on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_FREE_INODES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_FREE_INODES, "Total free inodes on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_TOTAL_INODES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_TOTAL_INODES, "Total inodes available on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_TIMEOUT_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(DRIVE_TIMEOUT_ERRORS_TOTAL, "Total timeout errors on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_IO_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(DRIVE_IO_ERRORS_TOTAL, "Total I/O errors on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_AVAILABILITY_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(DRIVE_AVAILABILITY_ERRORS_TOTAL, "Total availability errors (I/O errors, timeouts) on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_WAITING_IOMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WAITING_IO, "Total waiting I/O operations on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_API_LATENCY_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    let mut labels: Vec<&str> = ALL_DRIVE_LABELS.clone();
    labels.push(API_L);
    new_gauge_md(DRIVE_API_LATENCY_MICROS, "Average last minute latency in µs for drive API storage operations", &labels)
});
pub(crate) static DRIVE_HEALTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_HEALTH, "Drive health (0 = offline, 1 = healthy, 2 = healing)", &ALL_DRIVE_LABELS)
});

pub(crate) static DRIVE_OFFLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(DRIVE_OFFLINE_COUNT, "Count of offline drives", &[]));
pub(crate) static DRIVE_ONLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(DRIVE_ONLINE_COUNT, "Count of online drives", &[]));
pub(crate) static DRIVE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(DRIVE_COUNT, "Count of all drives", &[]));

// iostat related
pub(crate) static DRIVE_READS_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_READS_PER_SEC, "Reads per second on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_READS_KB_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_READS_KB_PER_SEC, "Kilobytes read per second on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_READS_AWAIT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_READS_AWAIT, "Average time for read requests served on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_WRITES_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WRITES_PER_SEC, "Writes per second on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_WRITES_KB_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WRITES_KB_PER_SEC, "Kilobytes written per second on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_WRITES_AWAIT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WRITES_AWAIT, "Average time for write requests served on a drive", &ALL_DRIVE_LABELS)
});
pub(crate) static DRIVE_PERC_UTIL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_PERC_UTIL, "Percentage of time the disk was busy", &ALL_DRIVE_LABELS)
});

pub(crate) fn get_current_drive_io_stats(app: &AppState) -> HashMap<String, admin_types::DiskIOStats> {
    let types = admin_types::METRICS_DISK;
    let drive_realtime_metrics = s3lite_rt::block_on(collect_local_metrics(
        app,
        types,
        &CollectMetricsOpts {
            hosts: HashSet::from([app.rt.local_node_name.read().clone()]),
            ..Default::default()
        },
    ));

    let mut stats: HashMap<String, admin_types::DiskIOStats> = HashMap::new();
    for (drive, drive_metric) in &drive_realtime_metrics.realtime_metrics.by_disk {
        stats.insert(drive.clone(), drive_metric.io_stats.clone());
    }
    stats
}

impl MetricValues {
    pub(crate) fn set_drive_basic_metrics(&mut self, drive: &admin_types::Disk, labels: &[&str]) {
        self.set(DRIVE_USED_BYTES, drive.used_space as f64, labels);
        self.set(DRIVE_FREE_BYTES, drive.available_space as f64, labels);
        self.set(DRIVE_TOTAL_BYTES, drive.total_space as f64, labels);
        self.set(DRIVE_USED_INODES, drive.used_inodes as f64, labels);
        self.set(DRIVE_FREE_INODES, drive.free_inodes as f64, labels);
        self.set(DRIVE_TOTAL_INODES, (drive.used_inodes + drive.free_inodes) as f64, labels);

        let health: f64;
        match drive.healing {
            true => {
                health = DRIVE_HEALTH_HEALING;
            }
            false => {
                if drive.state == "ok" {
                    health = DRIVE_HEALTH_ONLINE;
                } else {
                    health = DRIVE_HEALTH_OFFLINE;
                }
            }
        }
        self.set(DRIVE_HEALTH, health, labels);
    }

    pub(crate) fn set_drive_api_metrics(&mut self, disk: &admin_types::Disk, labels: &[&str]) {
        let Some(metrics) = &disk.metrics else { return };

        self.set(DRIVE_TIMEOUT_ERRORS_TOTAL, metrics.total_errors_timeout as f64, labels);
        self.set(DRIVE_IO_ERRORS_TOTAL, (metrics.total_errors_availability - metrics.total_errors_timeout) as f64, labels);
        self.set(DRIVE_AVAILABILITY_ERRORS_TOTAL, metrics.total_errors_availability as f64, labels);
        self.set(DRIVE_WAITING_IO, metrics.total_waiting as f64, labels);

        // Append the api label for the drive API latencies.
        let mut labels: Vec<String> = labels.iter().map(std::string::ToString::to_string).collect();
        labels.push("api".to_string());
        labels.push("".to_string());
        let last_idx = labels.len() - 1;
        for (api_name, latency) in &metrics.last_minute {
            labels[last_idx] = "storage.".to_string() + api_name;
            let label_refs: Vec<&str> = labels.iter().map(std::string::String::as_str).collect();
            self.set(DRIVE_API_LATENCY_MICROS, latency.avg().as_micros() as f64, &label_refs);
        }
    }

    pub(crate) fn set_drive_io_stat_metrics(&mut self, io_stats: &DriveIOStatMetrics, labels: &[&str]) {
        self.set(DRIVE_READS_PER_SEC, io_stats.reads_per_sec, labels);
        self.set(DRIVE_READS_KB_PER_SEC, io_stats.reads_kb_per_sec, labels);
        if io_stats.reads_per_sec > 0.0 {
            self.set(DRIVE_READS_AWAIT, io_stats.reads_await, labels);
        }

        self.set(DRIVE_WRITES_PER_SEC, io_stats.writes_per_sec, labels);
        self.set(DRIVE_WRITES_KB_PER_SEC, io_stats.writes_kb_per_sec, labels);
        if io_stats.writes_per_sec > 0.0 {
            self.set(DRIVE_WRITES_AWAIT, io_stats.writes_await, labels);
        }

        self.set(DRIVE_PERC_UTIL, io_stats.perc_util, labels);
    }
}

/// loadDriveMetrics - `MetricsLoaderFn` for node drive metrics.
pub(crate) fn load_drive_metrics(ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let Ok(drive_metrics) = cache.drive_metrics.get_value().inspect_err(|error| metrics_log_if(ctx, Some(error), &[])) else {
        return Ok(());
    };

    for disk in &drive_metrics.storage_info.disks {
        let pool_index = disk.pool_index.to_string();
        let set_index = disk.set_index.to_string();
        let disk_index = disk.disk_index.to_string();
        let labels: Vec<&str> = vec![
            DRIVE_L, &disk.drive_path,
            POOL_INDEX_L, &pool_index,
            SET_INDEX_L, &set_index,
            DRIVE_INDEX_L, &disk_index,
        ];

        metrics.set_drive_basic_metrics(disk, &labels);
        if let Some(dm) = drive_metrics.io_stats.get(&disk.drive_path) {
            metrics.set_drive_io_stat_metrics(dm, &labels);
        }
        metrics.set_drive_api_metrics(disk, &labels);
    }

    metrics.set(DRIVE_OFFLINE_COUNT, drive_metrics.offline_drives as f64, &[]);
    metrics.set(DRIVE_ONLINE_COUNT, drive_metrics.online_drives as f64, &[]);
    metrics.set(DRIVE_COUNT, drive_metrics.total_drives as f64, &[]);

    Ok(())
}

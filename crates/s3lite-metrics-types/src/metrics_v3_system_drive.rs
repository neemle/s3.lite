//! PORT OF go-src/cmd/metrics-v3-system-drive.go (234 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::CollectMetricsOpts;
use s3lite_service_core::cmd::DRIVE_API_LATENCY_MICROS;
use s3lite_service_core::cmd::DRIVE_AVAILABILITY_ERRORS_TOTAL;
use s3lite_service_core::cmd::DRIVE_FREE_BYTES;
use s3lite_service_core::cmd::DRIVE_FREE_INODES;
use s3lite_service_core::cmd::DRIVE_HEALTH;
use s3lite_service_core::cmd::DRIVE_IO_ERRORS_TOTAL;
use s3lite_service_core::cmd::DRIVE_PERC_UTIL;
use s3lite_service_core::cmd::DRIVE_READS_AWAIT;
use s3lite_service_core::cmd::DRIVE_READS_KB_PER_SEC;
use s3lite_service_core::cmd::DRIVE_READS_PER_SEC;
use s3lite_service_core::cmd::DRIVE_TIMEOUT_ERRORS_TOTAL;
use s3lite_service_core::cmd::DRIVE_TOTAL_BYTES;
use s3lite_service_core::cmd::DRIVE_TOTAL_INODES;
use s3lite_service_core::cmd::DRIVE_USED_BYTES;
use s3lite_service_core::cmd::DRIVE_USED_INODES;
use s3lite_service_core::cmd::DRIVE_WAITING_IO;
use s3lite_service_core::cmd::DRIVE_WRITES_AWAIT;
use s3lite_service_core::cmd::DRIVE_WRITES_KB_PER_SEC;
use s3lite_service_core::cmd::DRIVE_WRITES_PER_SEC;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use crate::collect_local_metrics;
use s3lite_service_core::cmd::metrics_log_if;
use crate::new_counter_md;
use crate::new_gauge_md;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

// label constants
pub const DRIVE_L: &str = "drive";
pub const POOL_INDEX_L: &str = "pool_index";
pub const SET_INDEX_L: &str = "set_index";
pub const DRIVE_INDEX_L: &str = "drive_index";

pub const API_L: &str = "api";

pub const SECTOR_SIZE: u64 = 512;
pub const KIB: f64 = (1 << 10) as f64;


pub static ALL_DRIVE_LABELS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![DRIVE_L, POOL_INDEX_L, SET_INDEX_L, DRIVE_INDEX_L]);


pub const DRIVE_OFFLINE_COUNT: &str = "offline_count";
pub const DRIVE_ONLINE_COUNT: &str = "online_count";
pub const DRIVE_COUNT: &str = "count";


pub static DRIVE_USED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_USED_BYTES, "Total storage used on a drive in bytes", &ALL_DRIVE_LABELS)
});
pub static DRIVE_FREE_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_FREE_BYTES, "Total storage free on a drive in bytes", &ALL_DRIVE_LABELS)
});
pub static DRIVE_TOTAL_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_TOTAL_BYTES, "Total storage available on a drive in bytes", &ALL_DRIVE_LABELS)
});
pub static DRIVE_USED_INODES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_USED_INODES, "Total used inodes on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_FREE_INODES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_FREE_INODES, "Total free inodes on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_TOTAL_INODES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_TOTAL_INODES, "Total inodes available on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_TIMEOUT_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(DRIVE_TIMEOUT_ERRORS_TOTAL, "Total timeout errors on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_IO_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(DRIVE_IO_ERRORS_TOTAL, "Total I/O errors on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_AVAILABILITY_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(DRIVE_AVAILABILITY_ERRORS_TOTAL, "Total availability errors (I/O errors, timeouts) on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_WAITING_IOMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WAITING_IO, "Total waiting I/O operations on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_API_LATENCY_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    let mut labels: Vec<&str> = ALL_DRIVE_LABELS.clone();
    labels.push(API_L);
    new_gauge_md(DRIVE_API_LATENCY_MICROS, "Average last minute latency in µs for drive API storage operations", &labels)
});
pub static DRIVE_HEALTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_HEALTH, "Drive health (0 = offline, 1 = healthy, 2 = healing)", &ALL_DRIVE_LABELS)
});

pub static DRIVE_OFFLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(DRIVE_OFFLINE_COUNT, "Count of offline drives", &[]));
pub static DRIVE_ONLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(DRIVE_ONLINE_COUNT, "Count of online drives", &[]));
pub static DRIVE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(DRIVE_COUNT, "Count of all drives", &[]));

// iostat related
pub static DRIVE_READS_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_READS_PER_SEC, "Reads per second on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_READS_KB_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_READS_KB_PER_SEC, "Kilobytes read per second on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_READS_AWAIT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_READS_AWAIT, "Average time for read requests served on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_WRITES_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WRITES_PER_SEC, "Writes per second on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_WRITES_KB_PER_SEC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WRITES_KB_PER_SEC, "Kilobytes written per second on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_WRITES_AWAIT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_WRITES_AWAIT, "Average time for write requests served on a drive", &ALL_DRIVE_LABELS)
});
pub static DRIVE_PERC_UTIL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(DRIVE_PERC_UTIL, "Percentage of time the disk was busy", &ALL_DRIVE_LABELS)
});

pub fn get_current_drive_io_stats(app: &AppState) -> HashMap<String, admin_types::DiskIOStats> {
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


/// loadDriveMetrics - `MetricsLoaderFn` for node drive metrics.
pub fn load_drive_metrics(ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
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

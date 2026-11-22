//! PORT OF go-src/cmd/metrics-v3-system-drive.go (234 lines)
#![warn(unused_must_use)]

use s3lite_metrics_types::DRIVE_COUNT;
use s3lite_metrics_types::DRIVE_INDEX_L;
use s3lite_metrics_types::DRIVE_L;
use s3lite_metrics_types::DRIVE_OFFLINE_COUNT;
use s3lite_metrics_types::DRIVE_ONLINE_COUNT;
use s3lite_metrics_types::DriveIOStatMetrics;
use s3lite_metrics_types::MetricDescriptor;
use s3lite_metrics_types::MetricValues;
use s3lite_metrics_types::POOL_INDEX_L;
use s3lite_metrics_types::SET_INDEX_L;
use s3lite_metrics_types::new_counter_md;
use s3lite_metrics_types::new_gauge_md;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;


pub const API_L: &str = "api";


pub const DRIVE_HEALTH_OFFLINE: f64 = 0.0;
pub const DRIVE_HEALTH_ONLINE: f64 = 1.0;
pub const DRIVE_HEALTH_HEALING: f64 = 2.0;

pub static ALL_DRIVE_LABELS: LazyLock<Vec<&'static str>> = LazyLock::new(|| vec![DRIVE_L, POOL_INDEX_L, SET_INDEX_L, DRIVE_INDEX_L]);

pub const DRIVE_USED_BYTES: &str = "used_bytes";
pub const DRIVE_FREE_BYTES: &str = "free_bytes";
pub const DRIVE_TOTAL_BYTES: &str = "total_bytes";
pub const DRIVE_USED_INODES: &str = "used_inodes";
pub const DRIVE_FREE_INODES: &str = "free_inodes";
pub const DRIVE_TOTAL_INODES: &str = "total_inodes";
pub const DRIVE_TIMEOUT_ERRORS_TOTAL: &str = "timeout_errors_total";
pub const DRIVE_IO_ERRORS_TOTAL: &str = "io_errors_total";
pub const DRIVE_AVAILABILITY_ERRORS_TOTAL: &str = "availability_errors_total";
pub const DRIVE_WAITING_IO: &str = "waiting_io";
pub const DRIVE_API_LATENCY_MICROS: &str = "api_latency_micros";
pub const DRIVE_HEALTH: &str = "health";


// iostat related
pub const DRIVE_READS_PER_SEC: &str = "reads_per_sec";
pub const DRIVE_READS_KB_PER_SEC: &str = "reads_kb_per_sec";
pub const DRIVE_READS_AWAIT: &str = "reads_await";
pub const DRIVE_WRITES_PER_SEC: &str = "writes_per_sec";
pub const DRIVE_WRITES_KB_PER_SEC: &str = "writes_kb_per_sec";
pub const DRIVE_WRITES_AWAIT: &str = "writes_await";
pub const DRIVE_PERC_UTIL: &str = "perc_util";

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


impl MetricValues {
    pub fn set_drive_basic_metrics(&mut self, drive: &admin_types::Disk, labels: &[&str]) {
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

    pub fn set_drive_api_metrics(&mut self, disk: &admin_types::Disk, labels: &[&str]) {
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

    pub fn set_drive_io_stat_metrics(&mut self, io_stats: &DriveIOStatMetrics, labels: &[&str]) {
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


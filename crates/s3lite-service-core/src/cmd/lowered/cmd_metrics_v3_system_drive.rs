//! Items lowered out of `cmd/metrics_v3_system_drive` so that the crates form a DAG (services split, phase A).

use crate::cmd::DriveIOStatMetrics;
use crate::cmd::MetricValues;
use s3lite_admin_types as admin_types;

pub(crate) const DRIVE_HEALTH_OFFLINE: f64 = 0.0;

pub(crate) const DRIVE_HEALTH_ONLINE: f64 = 1.0;

pub(crate) const DRIVE_HEALTH_HEALING: f64 = 2.0;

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

// iostat related
pub(crate) const DRIVE_READS_PER_SEC: &str = "reads_per_sec";

pub(crate) const DRIVE_READS_KB_PER_SEC: &str = "reads_kb_per_sec";

pub(crate) const DRIVE_READS_AWAIT: &str = "reads_await";

pub(crate) const DRIVE_WRITES_PER_SEC: &str = "writes_per_sec";

pub(crate) const DRIVE_WRITES_KB_PER_SEC: &str = "writes_kb_per_sec";

pub(crate) const DRIVE_WRITES_AWAIT: &str = "writes_await";

pub(crate) const DRIVE_PERC_UTIL: &str = "perc_util";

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

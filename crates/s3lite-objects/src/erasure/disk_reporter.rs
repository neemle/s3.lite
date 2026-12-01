use crate::*;
use crate::prelude::Arc;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::erasure::disk_info::disk_err_to_drive_state;

#[cfg(test)]
mod disk_reporter_tests;

/// Builds the drive report of one disk of a set.
pub(super) struct DiskReporter {
    pub(super) include_metrics: bool,
}

impl DiskReporter {
pub(super) async fn report(&self, disk: Option<Arc<dyn StorageAPI>>, endpoint: &Endpoint) -> admin_types::Disk {
        let mut report = admin_types::Disk {
            endpoint: endpoint.string(),
            pool_index: endpoint.pool_idx,
            set_index: endpoint.set_idx,
            disk_index: endpoint.disk_idx,
            local: endpoint.is_local,
            ..Default::default()
        };
        let Some(disk) = disk else {
            // disks[index] == OfflineDisk
            report.state = disk_err_to_drive_state(Some(&StorageError::DiskNotFound.into()));
            return report;
        };
        let (info, error) = match disk.disk_info(&Ctx::background(), DiskInfoOptions { metrics: self.include_metrics, ..Default::default() }).await {
            Ok(info) => (info, None),
            Err(error) => (DiskInfo::default(), Some(error)),
        };
        Self::copy_usage(&mut report, &info);
        report.state = disk_err_to_drive_state(error.as_ref());
        report.heal_info = disk.healing().map(|healing| healing.to_healing_disk());
        report.metrics = Some(Self::metrics_of(&info));
        report
    }

fn copy_usage(report: &mut admin_types::Disk, info: &DiskInfo) {
        report.drive_path = info.mount_path.clone();
        report.total_space = info.total;
        report.used_space = info.used;
        report.available_space = info.free;
        if info.total > 0 {
            report.utilization = 100.0 * (info.used as f64 / info.total as f64);
        }
        report.uuid = info.id.clone();
        report.major = info.major;
        report.minor = info.minor;
        report.root_disk = info.root_disk;
        report.healing = info.healing;
        report.scanning = info.scanning;
        report.free_inodes = info.free_inodes;
        report.used_inodes = info.used_inodes;
    }

fn metrics_of(info: &DiskInfo) -> admin_types::DiskMetrics {
        let last_minute = info.metrics.last_minute.iter().filter(|(_, latency)| latency.n > 0).map(|(name, latency)| (name.clone(), latency.as_timed_action())).collect();
        admin_types::DiskMetrics {
            last_minute,
            api_calls: info.metrics.api_calls.iter().map(|(name, calls)| (name.clone(), *calls)).collect(),
            total_errors_availability: info.metrics.total_errors_availability,
            total_errors_timeout: info.metrics.total_errors_timeout,
            total_waiting: info.metrics.total_waiting,
            ..Default::default()
        }
    }
}

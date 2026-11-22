//! Items lowered out of `cmd/metrics_v3_system_drive` so that the crates form a DAG (services split, phase A).

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::CollectMetricsOpts;
use std::collections::HashMap;
use std::collections::HashSet;
use crate::MetricValues;
use crate::MetricsCache;
use s3lite_service_core::cmd::Result;
use crate::collect_local_metrics;
use s3lite_service_core::cmd::metrics_log_if;
use s3lite_admin_types;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

// label constants
pub const DRIVE_L: &str = "drive";

pub const POOL_INDEX_L: &str = "pool_index";

pub const SET_INDEX_L: &str = "set_index";

pub const DRIVE_INDEX_L: &str = "drive_index";

pub const SECTOR_SIZE: u64 = 512;

pub const KIB: f64 = (1 << 10) as f64;

pub const DRIVE_OFFLINE_COUNT: &str = "offline_count";

pub const DRIVE_ONLINE_COUNT: &str = "online_count";

pub const DRIVE_COUNT: &str = "count";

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

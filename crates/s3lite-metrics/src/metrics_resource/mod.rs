//! PORT OF go-src/cmd/metrics-resource.go (493 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod resource_metrics_collection_interval_tests;
#[cfg(test)]
mod impl_collector_srv_resource_collector_tests;

mod constants;
mod resource_metrics;
mod resource_updater;
mod srv_resource_collector_impls;

pub use constants::{
    CPU_LOAD1, CPU_LOAD15, CPU_LOAD15_PERC, CPU_LOAD1_PERC, CPU_LOAD5, CPU_LOAD5_PERC, CPU_NICE,
    CPU_STEAL, CPU_SYSTEM, CPU_USER, INTERFACE_RX_BYTES, INTERFACE_RX_ERRORS, INTERFACE_TX_BYTES,
    INTERFACE_TX_ERRORS, PERC_UTIL, READS_AWAIT, READS_KB_PER_SEC, READS_PER_SEC,
    RESOURCE_METRICS_COLLECTION_INTERVAL, TOTAL_INODES, USED_INODES, WRITES_AWAIT,
    WRITES_KB_PER_SEC, WRITES_PER_SEC,
};
pub use resource_metrics::{
    collect_drive_metrics, collect_local_resource_metrics, collect_resource_metrics_every,
    init_latest_values, init_metrics_resource, metrics_resource_handler,
    new_srv_resource_collector, update_drive_io_stats, update_resource_metrics,
};

#[cfg(test)]
use resource_updater::ResourceUpdater;

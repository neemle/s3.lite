//! PORT OF go-src/cmd/bucket-replication-metrics.go (526 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod active_worker_stat_update;
mod queue_cache_data;
mod queue_cache;
mod queue_cache_constructors;
mod in_queue_stats;
mod proxy_stats_cache_data;
mod proxy_stats_cache;
mod constants;

pub use active_worker_stat_update::ActiveWorkerStatUpdate;
pub use queue_cache_data::QueueCacheData;
pub use queue_cache::QueueCache;
pub use queue_cache_constructors::{new_in_queue_stats, new_proxy_stats_cache, new_queue_cache};
pub use in_queue_stats::InQueueStats;
pub use proxy_stats_cache_data::ProxyStatsCacheData;
pub use proxy_stats_cache::ProxyStatsCache;
pub use constants::{
    GET_OBJECT_API, GET_OBJECT_TAGGING_API, HEAD_OBJECT_API, PUT_OBJECT_TAGGING_API,
    REMOVE_OBJECT_TAGGING_API,
};
pub use s3lite_types::reloc::replication::RunningStat;
pub use s3lite_types::reloc::replication::BETA;
pub use s3lite_types::reloc::replication::RateMeasurementData;
pub use s3lite_types::reloc::replication::RateMeasurement;
pub use s3lite_types::reloc::replication::new_rate_measurement;
pub use s3lite_types::reloc::replication::exponential_moving_average;
pub use s3lite_types::reloc::replication::ActiveWorkerStat;
pub use s3lite_types::reloc::replication::QStat;
pub use s3lite_types::reloc::replication::InQueueMetric;
pub use s3lite_types::reloc::replication::XferStats;
pub use s3lite_types::reloc::replication::new_xfer_stats;
pub use s3lite_types::reloc::replication::calc_avg;
pub use s3lite_types::reloc::replication::ReplicationMRFStats;
pub use s3lite_types::reloc::replication::SMA;
pub use s3lite_types::reloc::replication::new_sma;
pub use s3lite_types::reloc::replication::DEFAULT_WINDOW_SIZE;
pub use crate::admin_types::ProxyMetric;

//! The v3 replication metrics of a node: its queue of objects, its workers and its transfer rate.

use s3lite_ctx::Ctx;
use crate::metrics_v3_replication::set_queue_metrics;
use crate::*;
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_types::cmd::LARGE;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use s3lite_types::reloc::replication::QStat;
use crate::REPLICATION_AVERAGE_ACTIVE_WORKERS_MD;
use crate::REPLICATION_AVERAGE_DATA_TRANSFER_RATE_MD;
use crate::REPLICATION_AVERAGE_QUEUED_BYTES_MD;
use crate::REPLICATION_AVERAGE_QUEUED_COUNT_MD;
use crate::REPLICATION_CURRENT_ACTIVE_WORKERS_MD;
use crate::REPLICATION_CURRENT_DATA_TRANSFER_RATE_MD;
use crate::REPLICATION_LAST_MINUTE_QUEUED_BYTES_MD;
use crate::REPLICATION_LAST_MINUTE_QUEUED_COUNT_MD;
use crate::REPLICATION_MAX_ACTIVE_WORKERS_MD;
use crate::REPLICATION_MAX_DATA_TRANSFER_RATE_MD;
use crate::REPLICATION_MAX_QUEUED_BYTES_MD;
use crate::REPLICATION_MAX_QUEUED_COUNT_MD;
use crate::REPLICATION_MRF_DROPPED_BYTES_MD;
use crate::REPLICATION_MRF_DROPPED_OPERATIONS_MD;
use crate::REPLICATION_RECENT_BACKLOG_COUNT_MD;
use s3lite_types::cmd::ReplQNodeStats;
use s3lite_types::cmd::TOTAL;
use s3lite_types::reloc::replication::XferStats;
use crate::load_cluster_replication_metrics;
use s3lite_service_core::cmd::new_metric_values;
use s3lite_service_core::cmd::new_metrics_cache;
fn values(metrics: &MetricValues, name: &str) -> Vec<f64> {
    metrics.values.get(name).map(|samples| samples.iter().map(|sample| sample.value).collect()).unwrap_or_default()
}

fn fresh() -> MetricValues {
    let descriptors = [&REPLICATION_AVERAGE_ACTIVE_WORKERS_MD, &REPLICATION_AVERAGE_QUEUED_BYTES_MD, &REPLICATION_AVERAGE_QUEUED_COUNT_MD, &REPLICATION_AVERAGE_DATA_TRANSFER_RATE_MD, &REPLICATION_CURRENT_ACTIVE_WORKERS_MD, &REPLICATION_CURRENT_DATA_TRANSFER_RATE_MD, &REPLICATION_LAST_MINUTE_QUEUED_BYTES_MD, &REPLICATION_LAST_MINUTE_QUEUED_COUNT_MD, &REPLICATION_MAX_ACTIVE_WORKERS_MD, &REPLICATION_MAX_QUEUED_BYTES_MD, &REPLICATION_MAX_QUEUED_COUNT_MD, &REPLICATION_MAX_DATA_TRANSFER_RATE_MD, &REPLICATION_RECENT_BACKLOG_COUNT_MD, &REPLICATION_MRF_DROPPED_OPERATIONS_MD, &REPLICATION_MRF_DROPPED_BYTES_MD];
    new_metric_values(descriptors.iter().map(|descriptor| (descriptor.name.clone(), (**descriptor).clone())).collect())
}

fn queue() -> ReplQNodeStats {
    let mut queue = ReplQNodeStats::default();
    queue.q_stats.curr = QStat { count: 4.0, bytes: 40.0 };
    queue.q_stats.avg = QStat { count: 2.0, bytes: 20.0 };
    queue.q_stats.max = QStat { count: 8.0, bytes: 80.0 };
    queue.active_workers.curr = 3;
    queue.active_workers.max = 5;
    queue.mrf_stats.last_failed_count = 6;
    queue.mrf_stats.total_dropped_count = 7;
    queue.mrf_stats.total_dropped_bytes = 700;
    queue
}

#[test]
fn the_queue_of_a_node_is_reported_with_its_workers_and_failures() {
    let mut metrics = fresh();
    set_queue_metrics(&mut metrics, &queue());
    assert_eq!((values(&metrics, "last_minute_queued_count"), values(&metrics, "average_queued_bytes"), values(&metrics, "max_queued_count")), (vec![4.0], vec![20.0], vec![8.0]));
    assert_eq!((values(&metrics, "current_active_workers"), values(&metrics, "max_active_workers")), (vec![3.0], vec![5.0]));
    assert_eq!((values(&metrics, "recent_backlog_count"), values(&metrics, "mrf_dropped_operations_total"), values(&metrics, "mrf_dropped_bytes_total")), (vec![6.0], vec![7.0], vec![700.0]));
}

#[test]
fn the_transfer_rate_is_reported_once_there_are_transfers() {
    let mut idle = fresh();
    set_queue_metrics(&mut idle, &queue());
    assert!(values(&idle, "current_data_transfer_rate").is_empty());
    let mut busy_queue = queue();
    busy_queue.xfer_stats.insert(TOTAL.to_string(), XferStats { curr: 100.0, avg: 50.0, peak: 200.0, ..Default::default() });
    let mut busy = fresh();
    set_queue_metrics(&mut busy, &busy_queue);
    // The current rate of a copy of the statistics is the one its measurement gives: this one has none.
    assert_eq!((values(&busy, "current_data_transfer_rate"), values(&busy, "average_data_transfer_rate"), values(&busy, "max_data_transfer_rate")), (Vec::<f64>::new(), vec![50.0], vec![200.0]));
}

#[test]
fn transfers_of_other_kinds_than_the_total_leave_the_total_at_zero() {
    let mut other = queue();
    other.xfer_stats.insert(LARGE.to_string(), XferStats { curr: 100.0, ..Default::default() });
    let mut metrics = fresh();
    set_queue_metrics(&mut metrics, &other);
    assert!(values(&metrics, "current_data_transfer_rate").is_empty());
}

#[test]
fn a_node_without_replication_statistics_reports_nothing() {
    let mut metrics = fresh();
    load_cluster_replication_metrics(&AppState::new().repl, &Ctx::background(), &mut metrics, &idle_cache()).unwrap();
    assert!(metrics.values.is_empty());
}

fn idle_cache() -> MetricsCache {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    Arc::try_unwrap(new_metrics_cache(app)).ok().expect("the cache is not shared")
}

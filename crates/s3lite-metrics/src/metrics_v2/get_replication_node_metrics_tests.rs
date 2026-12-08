//! The v2 replication metrics of a site: the replication to a target site and the requests proxied to other sites.

use crate::metrics_v2::metrics_node::{
    link_metrics, queue_metrics, replication_queue_metrics, site_proxied_metrics,
    site_summary_metrics, site_target_metrics,
};
use crate::cmd::{AppState, CLUSTER_METRIC_NAMESPACE, EpHealth, LatencyStat, MetricV2};
use std::time::Duration;
use std::collections::HashMap;
use s3lite_types::reloc::replication::{QStat, XferStats};
use s3lite_types::cmd::{ReplQNodeStats, TOTAL};
use s3lite_admin_types as admin_types;
use s3lite_time::Timestamp;

fn target(endpoint: &str) -> admin_types::SRMetric {
    let mut metric = admin_types::SRMetric { endpoint: endpoint.to_string(), replicated_size: 9_000, replicated_count: 9, ..Default::default() };
    metric.failed.last_minute = admin_types::RStat { count: 1.0, bytes: 10 };
    metric.failed.last_hour = admin_types::RStat { count: 2.0, bytes: 20 };
    metric.failed.totals = admin_types::RStat { count: 3.0, bytes: 30 };
    metric
}

#[test]
fn a_target_site_reports_its_failures_in_three_windows_and_what_was_sent() {
    let metrics = site_target_metrics(&target("https://site2:9000"));
    assert_eq!(metrics.len(), 8);
    assert!(metrics.iter().all(|metric| metric.variable_labels == HashMap::from([("endpoint".to_string(), "https://site2:9000".to_string())])));
    assert!(metrics.iter().all(|metric| metric.description.namespace == CLUSTER_METRIC_NAMESPACE.get()));
    assert_eq!(metrics.iter().map(|metric| metric.value).collect::<Vec<_>>(), [10.0, 1.0, 20.0, 2.0, 30.0, 3.0, 9_000.0, 9.0]);
}

#[test]
fn a_target_that_denied_access_reports_the_credential_errors_too() {
    let mut denied = target("https://site2:9000");
    denied.failed.err_counts.insert("AccessDenied".to_string(), 5);
    denied.failed.err_counts.insert("Timeout".to_string(), 8);
    let metrics = site_target_metrics(&denied);
    assert_eq!(metrics.len(), 9);
    assert_eq!(metrics.last().unwrap().value, 5.0);
    assert_eq!(metrics.last().unwrap().variable_labels["endpoint"], "https://site2:9000");
}

#[test]
fn the_proxied_requests_are_reported_with_their_failures_without_labels() {
    let proxied = admin_types::ReplProxyMetric {
        get_total: 1,
        head_total: 2,
        put_tag_total: 3,
        get_tag_total: 4,
        rmv_tag_total: 5,
        get_failed_total: 6,
        head_failed_total: 7,
        put_tag_failed_total: 8,
        get_tag_failed_total: 9,
        rmv_tag_failed_total: 10,
    };
    let metrics = site_proxied_metrics(&proxied);
    assert_eq!(metrics.iter().map(|metric| metric.value).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
    assert!(metrics.iter().all(|metric| metric.variable_labels.is_empty() && metric.description.namespace == CLUSTER_METRIC_NAMESPACE.get()));
}

fn queue_with(queued: f64, transfers: bool) -> ReplQNodeStats {
    let mut queue = ReplQNodeStats::default();
    queue.q_stats.curr = QStat { count: queued, bytes: queued * 10.0 };
    queue.q_stats.avg = QStat { count: queued / 2.0, bytes: queued * 5.0 };
    queue.q_stats.max = QStat { count: queued * 2.0, bytes: queued * 20.0 };
    queue.active_workers.curr = 3;
    queue.mrf_stats.last_failed_count = 4;
    if transfers {
        queue.xfer_stats.insert(TOTAL.to_string(), XferStats { curr: 100.0, avg: 50.0, peak: 200.0, ..Default::default() });
    }
    queue
}

fn value_of(metrics: &[MetricV2], name: &str) -> f64 {
    metrics.iter().find(|metric| metric.description.name == name).unwrap_or_else(|| panic!("no {name}")).value
}

#[test]
fn a_queue_with_objects_reports_its_current_average_and_maximum_volume() {
    let metrics = queue_metrics(&queue_with(8.0, true));
    assert_eq!(metrics.len(), 15);
    assert_eq!((value_of(&metrics, "last_minute_queued_count"), value_of(&metrics, "last_minute_queued_bytes")), (8.0, 80.0));
    assert_eq!((value_of(&metrics, "average_queued_count"), value_of(&metrics, "max_queued_bytes")), (4.0, 160.0));
    assert_eq!((value_of(&metrics, "current_transfer_rate"), value_of(&metrics, "average_transfer_rate"), value_of(&metrics, "max_transfer_rate")), (100.0, 50.0, 200.0));
    assert_eq!((value_of(&metrics, "current_active_workers"), value_of(&metrics, "recent_backlog_count")), (3.0, 4.0));
}

#[test]
fn a_queue_without_objects_and_transfers_reports_zeros_for_both() {
    let metrics = queue_metrics(&queue_with(0.0, false));
    assert_eq!((value_of(&metrics, "last_minute_queued_count"), value_of(&metrics, "max_queued_bytes"), value_of(&metrics, "current_transfer_rate")), (0.0, 0.0, 0.0));
    assert_eq!(value_of(&metrics, "current_active_workers"), 3.0);
}

#[test]
fn a_node_without_replication_statistics_reports_no_queue() {
    assert!(replication_queue_metrics(&AppState::new().repl).is_empty());
}

fn endpoint(online: bool, last_online: Timestamp, offline_for: Duration) -> EpHealth {
    EpHealth { online, last_online, offline_duration: offline_for, latency: LatencyStat { curr: Duration::from_millis(5), avg: Duration::from_millis(7), peak: Duration::from_millis(9), ..Default::default() }, ..Default::default() }
}

#[test]
fn an_online_link_reports_its_latency_and_no_downtime() {
    let health = HashMap::from([("https://dest:9000".to_string(), endpoint(true, Timestamp::now(), Duration::from_secs(30)))]);
    let metrics = link_metrics(&health);
    assert_eq!(metrics.len(), 6);
    assert!(metrics.iter().all(|metric| metric.variable_labels["endpoint"] == "https://dest:9000"));
    assert_eq!((value_of(&metrics, "current_link_latency_ms"), value_of(&metrics, "average_link_latency_ms"), value_of(&metrics, "max_link_latency_ms")), (5.0, 7.0, 9.0));
    assert_eq!((value_of(&metrics, "link_online"), value_of(&metrics, "link_offline_duration_seconds"), value_of(&metrics, "link_downtime_duration_seconds")), (1.0, 0.0, 30.0));
}

#[test]
fn an_offline_link_reports_how_long_it_has_been_down() {
    let health = HashMap::from([("https://dest:9000".to_string(), endpoint(false, Timestamp::now() - Duration::from_secs(100), Duration::from_secs(10)))]);
    let metrics = link_metrics(&health);
    assert_eq!(value_of(&metrics, "link_online"), 0.0);
    let down = value_of(&metrics, "link_offline_duration_seconds");
    assert!((100.0..110.0).contains(&down), "{down}");
    assert_eq!(value_of(&metrics, "link_downtime_duration_seconds"), down, "the downtime since the last time online outweighs the earlier one");
}

#[test]
fn an_offline_link_that_was_never_online_has_no_current_downtime() {
    let health = HashMap::from([("https://dest:9000".to_string(), endpoint(false, Timestamp::default(), Duration::from_secs(10)))]);
    let metrics = link_metrics(&health);
    assert_eq!((value_of(&metrics, "link_offline_duration_seconds"), value_of(&metrics, "link_downtime_duration_seconds")), (0.0, 10.0));
}

#[test]
fn the_site_reports_what_it_received_each_peer_and_what_it_proxied() {
    let mut summary = admin_types::SRMetricsSummary { replica_size: 700, replica_count: 7, ..Default::default() };
    summary.metrics.insert("dep-2".to_string(), target("https://site2:9000"));
    summary.proxied.get_total = 3;
    let metrics = site_summary_metrics(&summary);
    assert_eq!(metrics.len(), 2 + 8 + 10);
    assert_eq!((metrics[0].value, metrics[1].value), (700.0, 7.0));
    assert!(metrics[2..10].iter().all(|metric| metric.variable_labels["endpoint"] == "https://site2:9000"));
    assert_eq!(value_of(&metrics, "proxied_get_requests_total"), 3.0);
}

#[test]
fn a_site_without_peers_reports_what_it_received_and_what_it_proxied() {
    assert_eq!(site_summary_metrics(&admin_types::SRMetricsSummary::default()).len(), 2 + 10);
}

//! What a site keeps about the objects it replicated to the other sites, and what it reports of them.

use std::sync::Arc;
use std::time::Duration;
use s3lite_service_core::cmd::EpHealth;
use std::collections::HashMap;
use s3lite_types::cmd::LARGE;
use s3lite_service_core::cmd::ReplStat;
use s3lite_types::cmd::SMALL;
use s3lite_service_core::cmd::SRStats;
use s3lite_types::cmd::TOTAL;
use anyhow::anyhow;
fn completed(size: i64, duration: Duration, endpoint: &str) -> ReplStat {
    ReplStat { completed: true, transfer_size: size, transfer_duration: duration, endpoint: endpoint.to_string(), secure: true, ..Default::default() }
}

fn failed(size: i64) -> ReplStat {
    ReplStat { failed: true, transfer_size: size, endpoint: "site2.example.com:9000".to_string(), err: Some(anyhow!("connection reset")), ..Default::default() }
}

fn stats() -> SRStats {
    SRStats {
        replica_size: Arc::new(AtomicI64::new(0)),
        replica_count: Arc::new(AtomicI64::new(0)),
        status_by_deployment: Arc::new(PLRwLock::new(HashMap::new())),
        moving_avg_ticker: Duration::from_secs(2),
        lock: Arc::new(PLRwLock::new(())),
    }
}

#[test]
fn completed_transfers_are_counted_and_their_rates_summed_up() {
    let stats = stats();
    stats.update(&completed(1 << 20, Duration::from_millis(500), "site2.example.com:9000"), "dep-2");
    stats.update(&completed(100, Duration::from_millis(10), "site2.example.com:9000"), "dep-2");
    stats.update(&completed(50, Duration::ZERO, "site2.example.com:9000"), "dep-2");
    let statuses = stats.status_by_deployment.read();
    let status = &statuses["dep-2"];
    assert_eq!((status.replicated_count, status.replicated_size), (3, (1 << 20) + 150));
    assert_eq!((status.endpoint.as_str(), status.secure), ("site2.example.com:9000", true));
    let summary = status.transfer_summary();
    assert!(summary.contains_key(LARGE) && summary.contains_key(SMALL) && summary.contains_key(TOTAL));
}

#[test]
fn failed_transfers_are_counted_with_their_error() {
    let stats = stats();
    stats.update(&failed(10), "dep-2");
    stats.update(&ReplStat { pending: true, ..Default::default() }, "dep-2");
    let statuses = stats.status_by_deployment.read();
    assert_eq!(statuses["dep-2"].replicated_count, 0);
    assert_eq!(statuses["dep-2"].failed.to_metric().last_minute.count, 1.0);
}

#[test]
fn the_metric_of_a_target_tells_how_healthy_its_endpoint_is() {
    let stats = stats();
    stats.update(&completed(10, Duration::from_millis(5), "site2.example.com:9000"), "dep-2");
    let statuses = stats.status_by_deployment.read();
    let status = &statuses["dep-2"];
    let health = EpHealth { endpoint: "site2.example.com:9000".to_string(), online: true, offline_duration: Duration::from_secs(3), ..Default::default() };
    let known = status.to_metric("dep-2", &HashMap::from([("site2.example.com:9000".to_string(), health)]));
    assert!(known.online);
    assert_eq!((known.deployment_id.as_str(), known.endpoint.as_str(), known.total_downtime), ("dep-2", "site2.example.com:9000", Duration::from_secs(3)));
    let unknown = status.to_metric("dep-2", &HashMap::new());
    assert!(!unknown.online && unknown.endpoint.is_empty());
    assert_eq!(unknown.replicated_count, 1);
}

#[test]
fn the_moving_average_of_the_rates_is_updated_for_every_target() {
    let stats = stats();
    stats.update_moving_avg();
    stats.update(&completed(10, Duration::from_millis(5), "site2.example.com:9000"), "dep-2");
    stats.update(&completed(10, Duration::from_millis(5), "site3.example.com:9000"), "dep-3");
    stats.update_moving_avg();
    assert_eq!(stats.status_by_deployment.read().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_moving_average_is_tracked_until_the_server_stops() {
    let stats = stats();
    stats.update(&completed(10, Duration::from_millis(5), "site2.example.com:9000"), "dep-2");
    let tracker = tokio::spawn({
        let tracked = stats.clone();
        async move { tracked.track_ewma().await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!tracker.is_finished());
    tracker.abort();
}

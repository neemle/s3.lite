use super::super::target_health_tests::TargetHealth;
use super::*;
use std::sync::atomic::Ordering;

fn stats() -> SRStats {
    SRStats {
        replica_size: Arc::new(AtomicI64::new(0)),
        replica_count: Arc::new(AtomicI64::new(0)),
        status_by_deployment: Arc::new(PLRwLock::new(HashMap::new())),
        moving_avg_ticker: Duration::from_secs(2),
        lock: Arc::new(PLRwLock::new(())),
    }
}

#[tokio::test(start_paused = true)]
async fn the_site_statistics_tracker_processes_transfer_samples_and_stops_with_its_context() {
    let stats = stats();
    let ctx = Ctx::background();
    stats.update(&ReplStat {
        completed: true,
        transfer_size: 100,
        transfer_duration: Duration::from_millis(50),
        ..Default::default()
    }, "west");
    let measure = stats.status_by_deployment.read()["west"].xfer_rate_sml.as_ref().unwrap().measure.clone().unwrap();
    measure.lock.lock().start_time = Timestamp::now() - Duration::from_secs(1);
    assert_eq!(measure.bytes_since_last_window.load(Ordering::SeqCst), 100);

    tokio::join!(stats.track_ewma_until(&ctx), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(measure.bytes_since_last_window.load(Ordering::SeqCst), 0);
        assert!(measure.get_exp_moving_avg_bytes_per_second() > 0.0);
        ctx.cancel();
    });
}

#[tokio::test(start_paused = true)]
async fn creating_site_statistics_starts_its_background_tracker() {
    let stats = super::super::new_sr_stats();
    stats.update(&ReplStat {
        completed: true,
        transfer_size: 100,
        transfer_duration: Duration::from_millis(50),
        ..Default::default()
    }, "west");
    let measure = stats.status_by_deployment.read()["west"].xfer_rate_sml.as_ref().unwrap().measure.clone().unwrap();
    measure.lock.lock().start_time = Timestamp::now() - Duration::from_secs(1);
    tokio::time::sleep(stats.moving_avg_ticker).await;
    assert!(measure.get_exp_moving_avg_bytes_per_second() > 0.0);
}

#[tokio::test(start_paused = true)]
async fn the_site_statistics_worker_joins_when_its_run_context_is_cancelled() {
    let ctx = Ctx::background().child();
    let (stats, worker) = super::super::bucket_sr::new_sr_stats_with_context(&ctx);
    let wait = tokio::time::sleep(stats.moving_avg_ticker);
    wait.await;
    assert!(!worker.is_finished());

    ctx.cancel();

    tokio::time::timeout(stats.moving_avg_ticker, worker).await.unwrap().unwrap();
}

#[tokio::test(start_paused = true)]
async fn tracking_site_statistics_directly_updates_the_pending_transfer_rates() {
    let stats = stats();
    stats.update(&ReplStat {
        completed: true,
        transfer_size: 100,
        transfer_duration: Duration::from_millis(50),
        ..Default::default()
    }, "west");
    let measure = stats.status_by_deployment.read()["west"].xfer_rate_sml.as_ref().unwrap().measure.clone().unwrap();
    measure.lock.lock().start_time = Timestamp::now() - Duration::from_secs(1);

    assert!(tokio::time::timeout(Duration::from_secs(1), stats.track_ewma()).await.is_err());

    assert_eq!(measure.bytes_since_last_window.load(Ordering::SeqCst), 0);
    assert!(measure.get_exp_moving_avg_bytes_per_second() > 0.0);
}

#[test]
fn a_site_reports_completed_bytes_failed_bytes_and_endpoint_health_separately() {
    let stats = stats();
    let endpoint = "replica.example.test";
    let deployment = "west";
    stats.update(
        &ReplStat {
            pending: true,
            transfer_size: 100,
            endpoint: endpoint.into(),
            ..Default::default()
        },
        deployment,
    );
    stats.update(
        &ReplStat {
            completed: true,
            transfer_size: 100,
            transfer_duration: Duration::from_millis(50),
            endpoint: endpoint.into(),
            secure: true,
            ..Default::default()
        },
        deployment,
    );
    stats.update(
        &ReplStat {
            completed: true,
            transfer_size: 0,
            endpoint: endpoint.into(),
            secure: true,
            ..Default::default()
        },
        deployment,
    );
    stats.update(
        &ReplStat {
            failed: true,
            transfer_size: 40,
            endpoint: endpoint.into(),
            secure: true,
            err: Some(
                s3lite_s3client::ErrorResponse {
                    code: "AccessDenied".into(),
                    ..Default::default()
                }
                .into(),
            ),
            ..Default::default()
        },
        deployment,
    );
    stats.update_moving_avg();
    let last_online = Timestamp::parse_rfc3339("2026-11-30T11:00:00Z").unwrap();
    let health = HashMap::from([(
        endpoint.to_string(),
        EpHealth {
            endpoint: endpoint.into(),
            last_online,
            offline_duration: Duration::from_secs(3),
            online: true,
            ..Default::default()
        },
    )]);
    let app = AppState::new();
    app.repl
        .bucket_target_sys
        .svc_set(Some(Arc::new(TargetHealth::reporting(health))));
    let metric = stats.get(&app.repl).remove(deployment).unwrap();

    assert_eq!(metric.deployment_id, deployment);
    assert_eq!((metric.replicated_count, metric.replicated_size), (2, 100));
    assert_eq!((metric.failed.totals.count, metric.failed.totals.bytes), (1.0, 40));
    assert_eq!(metric.failed.err_counts["AccessDenied"], 1);
    assert_eq!(metric.endpoint, endpoint);
    assert_eq!(metric.last_online, last_online);
    assert_eq!(metric.total_downtime, Duration::from_secs(3));
    assert!(metric.online);
    assert_eq!(metric.xfer_stats[SMALL].n, 1);

    app.repl
        .bucket_target_sys
        .svc_set(Some(Arc::new(TargetHealth::default())));
    let without_health = stats.get(&app.repl).remove(deployment).unwrap();
    assert!(without_health.endpoint.is_empty());
    assert!(!without_health.online);
    assert_eq!(without_health.replicated_size, 100);
}

#[test]
fn peer_statistics_keep_existing_fields_when_a_partial_message_only_changes_the_count() {
    let stats = stats();
    stats.replica_size.store(300, Ordering::SeqCst);
    stats.replica_count.store(3, Ordering::SeqCst);
    stats.update(
        &ReplStat {
            completed: true,
            transfer_size: 100,
            transfer_duration: Duration::from_millis(50),
            endpoint: "replica.example.test".into(),
            secure: true,
            ..Default::default()
        },
        "west",
    );
    let mut received = self::stats();
    let encoded = stats.marshal_msg(Vec::new()).unwrap();
    assert!(received.unmarshal_msg(&encoded).unwrap().is_empty());

    let patch = msgp::append_map_header(Vec::new(), 1);
    let patch = msgp::append_string(patch, "ReplicaCount");
    let patch = msgp::append_int64(patch, 4);
    assert!(received.unmarshal_msg(&patch).unwrap().is_empty());

    assert_eq!(received.replica_size.load(Ordering::SeqCst), 300);
    assert_eq!(received.replica_count.load(Ordering::SeqCst), 4);
    let received_statuses = received.status_by_deployment.read();
    let status = &received_statuses["west"];
    assert_eq!(status.endpoint, "replica.example.test");
    assert!(status.secure);
    assert_eq!(status.replicated_size, 100);
    assert_eq!(status.replicated_count, 1);
}

#[test]
fn a_peer_report_without_a_count_keeps_the_previous_count() {
    let mut received = stats();
    received.replica_count.store(4, Ordering::SeqCst);
    let patch = msgp::append_map_header(Vec::new(), 1);
    let patch = msgp::append_string(patch, "ReplicaSize");
    let patch = msgp::append_int64(patch, 1024);

    assert!(received.unmarshal_msg(&patch).unwrap().is_empty());
    assert_eq!(received.replica_size.load(Ordering::SeqCst), 1024);
    assert_eq!(received.replica_count.load(Ordering::SeqCst), 4);
}

#[test]
fn a_truncated_peer_statistics_report_keeps_the_last_successful_counts() {
    let mut received = stats();
    received.replica_count.store(4, Ordering::SeqCst);
    received.replica_size.store(1024, Ordering::SeqCst);
    let message = msgp::append_map_header(Vec::new(), 2);
    let message = msgp::append_string(message, "ReplicaCount");
    let message = msgp::append_int64(message, 6);
    let truncated = msgp::append_string(message, "ReplicaSize");

    assert!(received.unmarshal_msg(&truncated).is_err());
    assert_eq!(received.replica_count.load(Ordering::SeqCst), 4);
    assert_eq!(received.replica_size.load(Ordering::SeqCst), 1024);
}

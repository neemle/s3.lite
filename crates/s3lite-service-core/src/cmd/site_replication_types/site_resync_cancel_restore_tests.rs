use super::*;

#[tokio::test]
async fn a_cancellation_during_startup_takes_precedence_over_the_older_loaded_snapshot() {
    let app = Box::leak(Box::new(AppState::new()));
    let metrics = SiteResyncMetrics {
        rw_mutex: PLRwLock::new(SiteResyncMetricsState::default()),
        repl: &app.repl,
        infra: &app.infra,
    };
    let sites = [admin_types::PeerInfo { deployment_id: "west".into(), ..Default::default() }];
    let started = SiteResyncStatus {
        depl_id: "west".into(),
        status: RESYNC_STARTED,
        target_replication_resync_status: TargetReplicationResyncStatus {
            resync_id: "weekly-backfill".into(),
            last_update: Timestamp::from_secs_nanos(1_790_000_000, 0),
            ..Default::default()
        },
        ..Default::default()
    };
    let (release, pending) = oneshot::channel();
    let mut pending = Some(pending);
    let mut loader = std::pin::pin!(metrics.restore_peers(&sites, "east", |_| {
        let old_snapshot = started.clone();
        let pending = pending.take().unwrap();
        async move {
            pending.await.unwrap();
            Ok(old_snapshot)
        }
    }));
    assert!(futures::poll!(&mut loader).is_pending());

    let mut cancelled = started.clone();
    cancelled.status = RESYNC_CANCELED;
    cancelled.last_update = started.last_update + Duration::from_secs(1);
    SiteResyncMetrics::record_finished(&mut metrics.rw_mutex.write(), &cancelled, |saved| {
        assert_eq!(saved.status, RESYNC_CANCELED);
        assert_eq!(saved.resync_id, started.resync_id);
        Ok(())
    }).unwrap();

    release.send(()).unwrap();
    loader.await.unwrap();

    let latest = metrics.status("west").unwrap();
    assert_eq!(latest.status, RESYNC_CANCELED);
    assert_eq!(latest.last_update, cancelled.last_update);
    assert_eq!(metrics.rw_mutex.read().peer_resync_map["west"].last_saved, cancelled.last_update);
}

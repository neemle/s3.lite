use super::*;

#[tokio::test(start_paused = true)]
async fn shutdown_stops_the_loader_while_it_waits_for_the_object_layer() {
    let app = Box::leak(Box::new(AppState::new()));
    let metrics = SiteResyncMetrics {
        rw_mutex: PLRwLock::new(SiteResyncMetricsState::default()),
        repl: &app.repl,
        infra: &app.infra,
    };
    let ctx = Ctx::background().child();
    let mut loader = std::pin::pin!(metrics.init(&ctx));
    assert!(futures::poll!(&mut loader).is_pending());

    ctx.cancel();

    tokio::time::timeout(Duration::from_millis(10), loader)
        .await
        .expect("shutdown should end the loader before the next retry");
}

#[test]
fn deleting_a_bucket_updates_active_resyncs_after_a_finished_peer() {
    for finished_status in [RESYNC_COMPLETED, RESYNC_FAILED] {
        let mut state = SiteResyncMetricsState::default();
        for (deployment_id, resync_id) in [("east", "resync-east"), ("west", "resync-west")] {
            let mut status = SiteResyncStatus {
                depl_id: deployment_id.into(),
                status: RESYNC_STARTED,
                tot_buckets: 2,
                bucket_statuses: HashMap::from([
                    ("archive".into(), RESYNC_PENDING),
                    ("photos".into(), RESYNC_PENDING),
                ]),
                ..Default::default()
            };
            status.resync_id = resync_id.into();
            state.peer_resync_map.insert(
                deployment_id.into(),
                ResyncState { resync_id: resync_id.into(), ..Default::default() },
            );
            state.resync_status.insert(resync_id.into(), status);
        }
        // The regression needs the finished peer to precede the active one in the same map traversal.
        let mut peers = state.peer_resync_map.values();
        let finished_id = peers.next().unwrap().resync_id.clone();
        let active_id = peers.next().unwrap().resync_id.clone();
        let finished = state.resync_status.get_mut(&finished_id).unwrap();
        finished.status = finished_status;
        finished.bucket_statuses.insert("archive".into(), finished_status);
        finished.bucket_statuses.insert("photos".into(), finished_status);

        state.delete_bucket("archive");

        assert_eq!(state.resync_status[&finished_id].bucket_statuses["archive"], finished_status);
        assert_eq!(
            state.resync_status[&active_id].bucket_statuses,
            HashMap::from([("photos".into(), RESYNC_PENDING)]),
        );
    }
}

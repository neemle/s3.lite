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

#[tokio::test]
async fn a_transient_write_failure_leaves_the_updated_resync_pending() {
    let app = Box::leak(Box::new(AppState::new()));
    let mut state = SiteResyncMetricsState::default();
    let last_update = Timestamp::now();
    let mut status = SiteResyncStatus { depl_id: "east".into(), status: RESYNC_COMPLETED, ..Default::default() };
    status.resync_id = "resync-east".into();
    status.last_update = last_update;
    state.peer_resync_map.insert(
        "east".into(),
        ResyncState { resync_id: "resync-east".into(), ..Default::default() },
    );
    state.resync_status.insert(status.resync_id.clone(), status);
    let metrics = SiteResyncMetrics { rw_mutex: PLRwLock::new(state), repl: &app.repl, infra: &app.infra };
    let attempts = parking_lot::Mutex::new(Vec::new());
    let write = |status: SiteResyncStatus| {
        let mut attempts = attempts.lock();
        attempts.push((status.resync_id.clone(), status.last_update));
        let first_attempt = attempts.len() == 1;
        async move {
            anyhow::ensure!(!first_attempt, "object store temporarily unavailable");
            Ok(())
        }
    };

    let initial = metrics.start_pending_saves_with(&write);
    assert_eq!(initial.len(), 1);
    for handle in initial {
        handle.await.unwrap();
    }

    let retry = metrics.start_pending_saves_with(&write);
    assert_eq!(retry.len(), 1, "a failed write must leave the status eligible for the next save");
    for handle in retry {
        handle.await.unwrap();
    }

    assert!(metrics.start_pending_saves_with(&write).is_empty());
    assert_eq!(*attempts.lock(), [("resync-east".into(), last_update), ("resync-east".into(), last_update)]);
}

#[tokio::test]
async fn restoring_resync_progress_skips_sites_that_have_never_run_a_resync() {
    let app = Box::leak(Box::new(AppState::new()));
    let metrics = SiteResyncMetrics {
        rw_mutex: PLRwLock::new(SiteResyncMetricsState::default()),
        repl: &app.repl,
        infra: &app.infra,
    };
    let peers = ["site-east", "site-new", "site-west"].map(|deployment_id| admin_types::PeerInfo {
        deployment_id: deployment_id.into(),
        ..Default::default()
    });
    let mut restored = SiteResyncStatus { depl_id: "site-west".into(), status: RESYNC_STARTED, ..Default::default() };
    restored.resync_id = "weekly-backfill".into();
    let mut read_ids = Vec::new();

    metrics.restore_peers(&peers, "site-east", |deployment_id| {
        let result = match deployment_id.as_str() {
            "site-new" => Err(ConfigError::NotFound.into()),
            "site-west" => Ok(restored.clone()),
            _ => panic!("unexpected peer {deployment_id}"),
        };
        read_ids.push(deployment_id);
        std::future::ready(result)
    }).await.unwrap();

    assert_eq!(read_ids, ["site-new", "site-west"]);
    assert!(metrics.status("site-new").is_err());
    assert_eq!(metrics.status("site-west").unwrap().resync_id, "weekly-backfill");

    let error = metrics.restore_peers(&peers[2..], "site-east", |_| {
        std::future::ready(Err(StorageError::FileCorrupt.into()))
    }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt));
}

use super::*;
use super::super::site_resync_workflow_tests::{metrics, replication_state, snapshot};

#[tokio::test(start_paused = true)]
async fn a_disabled_site_does_not_persist_resync_updates_on_the_save_tick() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let active = snapshot("west", "scheduled-backfill", RESYNC_STARTED);
    metrics.update_state(&active).unwrap();
    app.repl.site_replication_sys.svc_set(Some(Arc::new(DisabledSiteReplication)));
    let ctx = Ctx::background().child();
    tokio::join!(metrics.save(&ctx), async {
        tokio::time::sleep(SITE_RESYNC_SAVE_INTERVAL * 2).await;
        assert!(metrics.rw_mutex.read().pending_saves.is_empty());
        ctx.cancel();
    });
}

#[test]
fn a_completion_updates_the_current_run_and_late_reports_for_other_runs_leave_it_alone() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let active = snapshot("west", "current-backfill", RESYNC_STARTED);
    metrics.update_state(&active).unwrap();
    let late = ResyncOpts { resync_id: "expired-backfill".into(), bucket: "records".into(), ..Default::default() };
    metrics.inc_bucket(&app.repl, &late, RESYNC_COMPLETED);
    assert_eq!(metrics.status("west").unwrap().bucket_statuses["records"], RESYNC_PENDING);

    let completed = SiteResyncStatus { status: RESYNC_COMPLETED, ..active };
    metrics.update_state(&completed).unwrap();
    assert_eq!(metrics.status("west").unwrap().status, RESYNC_COMPLETED);
}

#[test]
fn an_untracked_bucket_result_does_not_replace_the_active_site_resync() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let active = snapshot("west", "current-backfill", RESYNC_STARTED);
    metrics.update_state(&active).unwrap();
    let removed_target = ResyncOpts { resync_id: active.resync_id.clone(), bucket: "records".into(), ..Default::default() };
    // The bucket worker returns NO_RESYNC when its target or run is no longer tracked.
    metrics.inc_bucket(&app.repl, &removed_target, NO_RESYNC);
    let current = metrics.status("west").unwrap();
    assert_eq!(current.status, RESYNC_STARTED);
    assert_eq!(current.bucket_statuses, active.bucket_statuses);
    assert_eq!(current.last_update, active.last_update);
}

#[tokio::test]
async fn a_status_request_for_an_unreadable_resync_does_not_report_that_no_resync_exists() {
    use crate::cmd::memory_objects_tests::MemoryObjects;
    use crate::cmd::site_replication_types::get_sr_resync_file_path;

    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let store = Arc::new(MemoryObjects::new("records"));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    store.set_document(&get_sr_resync_file_path("west"), vec![1, 2, 3]);
    let error = metrics.site_status(&app.repl, &objects, "west").await.unwrap_err();
    assert_eq!(error.to_string(), "site resync: no data");
}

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

#[tokio::test]
async fn the_resync_loader_reports_when_the_active_object_layer_has_no_replication_service() {
    use crate::cmd::memory_objects_tests::MemoryObjects;
    let app = Box::leak(Box::new(AppState::new()));
    app.repl.site_replication_sys.svc_set(Some(Arc::new(DisabledSiteReplication)));
    let metrics = metrics(app);
    let objects: Arc<dyn ObjectLayer> = Arc::new(MemoryObjects::new("records"));
    let error = metrics.load(Some(objects)).await.unwrap_err();
    assert_eq!(error.to_string(), "site replication is not configured");
    assert!(metrics.report("west").is_none());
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
async fn a_resync_save_retries_after_the_object_store_can_write_again() {
    use crate::cmd::memory_objects_tests::MemoryObjects;
    use crate::cmd::site_replication_types::get_sr_resync_file_path;

    let (app, _) = replication_state(true);
    let store = Arc::new(MemoryObjects::new("records"));
    *app.infra.objects.write() = Some(store.clone());
    let metrics = metrics(app);
    let active = snapshot("west", "pending-disk-write", RESYNC_STARTED);
    metrics.update_state(&active).unwrap();
    let path = get_sr_resync_file_path("west");

    *store.failure_on_write.lock() = Some(StorageError::DiskFull);
    let mut first = metrics.start_pending_saves();
    assert_eq!(first.len(), 1);
    first.pop().unwrap().await.unwrap();
    assert!(store.document(&path).is_none());

    *store.failure_on_write.lock() = None;
    let mut retried = metrics.start_pending_saves();
    assert_eq!(retried.len(), 1);
    retried.pop().unwrap().await.unwrap();
    let objects: Arc<dyn ObjectLayer> = store;
    let saved = load_site_resync_metadata(&objects, "west").await.unwrap();
    assert_eq!(saved.resync_id, active.resync_id);
    assert_eq!(saved.last_update, active.last_update);
    assert!(metrics.start_pending_saves().is_empty());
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

#[tokio::test]
async fn a_restarted_resync_waits_for_the_in_flight_save_and_then_persists_its_own_status() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let first = snapshot("west", "previous-run", RESYNC_STARTED);
    metrics.update_state(&first).unwrap();

    let (finished, pending) = tokio::sync::oneshot::channel::<()>();
    let pending = parking_lot::Mutex::new(Some(pending));
    let mut writes = metrics.start_pending_saves_with(|status| {
        assert_eq!(status.resync_id, "previous-run");
        let pending = pending.lock().take().unwrap();
        async move {
            pending.await?;
            Ok(())
        }
    });
    assert_eq!(writes.len(), 1);

    let next = snapshot("west", "next-run", RESYNC_STARTED);
    metrics.update_state(&next).unwrap();
    let later = |status: SiteResyncStatus| {
        assert_eq!(status.resync_id, "next-run");
        std::future::ready(Ok(()))
    };
    assert!(metrics.start_pending_saves_with(later).is_empty());

    finished.send(()).unwrap();
    writes.pop().unwrap().await.unwrap();
    let mut writes = metrics.start_pending_saves_with(later);
    assert_eq!(writes.len(), 1);
    writes.pop().unwrap().await.unwrap();
    assert!(metrics.start_pending_saves_with(later).is_empty());
    assert_eq!(metrics.report("west").unwrap().resync_id, "next-run");
}

#[tokio::test]
async fn a_peer_without_its_resync_record_does_not_prevent_other_peers_from_saving() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let departed = snapshot("departed", "old-run", RESYNC_STARTED);
    let active = snapshot("west", "current-run", RESYNC_STARTED);
    metrics.update_state(&departed).unwrap();
    metrics.update_state(&active).unwrap();
    // A caller pruning historical records can leave its peer index entry behind.
    assert!(metrics.rw_mutex.write().resync_status.remove(&departed.resync_id).is_some());

    assert!(metrics.report("departed").is_none());
    assert_eq!(metrics.status("departed").unwrap_err().to_string(), ERR_SR_NO_RESYNC.to_string());
    metrics.delete_bucket(&app.repl, "records");
    let mut saves = metrics.start_pending_saves();
    assert_eq!(saves.len(), 1);
    saves.pop().unwrap().await.unwrap();

    let saved = load_site_resync_metadata(&objects, "west").await.unwrap();
    assert_eq!(saved.resync_id, active.resync_id);
    assert_eq!(saved.bucket_statuses, HashMap::from([("photos".into(), RESYNC_PENDING)]));
}

#[tokio::test]
async fn a_saved_status_that_records_no_resync_is_read_but_is_not_scheduled_for_a_write() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let inactive = snapshot("west", "previous-run", NO_RESYNC);
    save_site_resync_metadata(&inactive, &objects).await.unwrap();

    metrics.load(Some(objects)).await.unwrap();

    let restored = metrics.status("west").unwrap();
    assert_eq!(restored.status, NO_RESYNC);
    assert_eq!(restored.last_update, inactive.last_update);
    assert!(metrics.start_pending_saves().is_empty());
}

#[test]
fn a_pending_update_does_not_replace_the_current_site_resync() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let active = snapshot("west", "current-run", RESYNC_STARTED);
    metrics.update_state(&active).unwrap();

    metrics.update_state(&snapshot("west", "pending-run", RESYNC_PENDING)).unwrap();

    let current = metrics.report("west").unwrap();
    assert_eq!(current.resync_id, active.resync_id);
    assert_eq!(current.resync_status, "Ongoing");
    assert_eq!(current.last_update, active.last_update);
}

#[tokio::test]
async fn a_finished_resync_remains_visible_and_pending_when_storage_is_unavailable() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let mut finished = snapshot("west", "restored-run", RESYNC_STARTED);
    save_site_resync_metadata(&finished, &objects).await.unwrap();
    *app.infra.objects.write() = None;
    finished = metrics.site_status(&app.repl, &objects, "west").await.unwrap();
    finished.status = RESYNC_CANCELED;
    finished.last_update += Duration::from_secs(1);

    let error = metrics.update_state(&finished).unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
    assert_eq!(metrics.status("west").unwrap().status, RESYNC_CANCELED);
    assert_eq!(load_site_resync_metadata(&objects, "west").await.unwrap().status, RESYNC_STARTED);

    *app.infra.objects.write() = Some(objects.clone());
    let mut writes = metrics.start_pending_saves();
    assert_eq!(writes.len(), 1);
    writes.pop().unwrap().await.unwrap();
    let saved = load_site_resync_metadata(&objects, "west").await.unwrap();
    assert_eq!(saved.status, RESYNC_CANCELED);
    assert_eq!(saved.last_update, finished.last_update);
}

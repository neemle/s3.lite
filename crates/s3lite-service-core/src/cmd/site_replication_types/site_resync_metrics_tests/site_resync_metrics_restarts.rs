use super::*;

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

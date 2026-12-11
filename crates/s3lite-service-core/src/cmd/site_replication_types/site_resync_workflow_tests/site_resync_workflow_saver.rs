use super::*;

#[tokio::test(start_paused = true)]
async fn the_running_saver_persists_new_resync_progress_on_its_save_interval() {
    let (app, objects) = replication_state(true);
    let metrics = Arc::new(metrics(app));
    metrics
        .update_state(&snapshot("west", "nightly-backfill", RESYNC_STARTED))
        .unwrap();
    let ctx = Ctx::background().child();
    let worker = tokio::spawn({
        let metrics = metrics.clone();
        let ctx = ctx.clone();
        async move { metrics.save(&ctx).await }
    });

    let stored = tokio::time::timeout(SITE_RESYNC_SAVE_INTERVAL * 2, async {
        loop {
            if let Ok(status) = load_site_resync_metadata(&objects, "west").await {
                break status;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the saver runs at its configured interval");
    assert_eq!(stored.resync_id, "nightly-backfill");
    assert_eq!(stored.status, RESYNC_STARTED);
    ctx.cancel();
    worker.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resync_completion_without_local_history_is_persisted_for_future_reads() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let completed = snapshot("west", "weekly-backfill", RESYNC_COMPLETED);
    assert!(metrics.status("west").is_err());

    metrics.update_state(&completed).unwrap();

    let from_disk = metrics.site_status(&app.repl, &objects, "west").await.unwrap();
    assert_eq!(from_disk.resync_id, "weekly-backfill");
    assert_eq!(from_disk.status, RESYNC_COMPLETED);
    assert_eq!(from_disk.last_update, completed.last_update);
}

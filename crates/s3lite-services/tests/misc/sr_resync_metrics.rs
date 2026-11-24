//! The in-memory state of the resync of the sites: what it keeps while site replication is on, what it ignores while it is
//! off, and how it is saved and loaded.
use parking_lot::RwLock;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::time::Duration;

fn metrics_of(app: &'static AppState) -> SiteResyncMetrics {
    SiteResyncMetrics { rw_mutex: RwLock::new(SiteResyncMetricsState::default()), repl: &app.repl, infra: &app.infra }
}

fn status_of(peer: &str, resync_id: &str, status: ResyncStatusType) -> SiteResyncStatus {
    SiteResyncStatus {
        version: 1,
        status,
        depl_id: peer.into(),
        target_replication_resync_status: TargetReplicationResyncStatus { resync_id: resync_id.into(), last_update: s3lite_time::Timestamp::now(), ..Default::default() },
        ..Default::default()
    }
}

fn options(resync_id: &str, bucket: &str) -> ResyncOpts {
    ResyncOpts { bucket: bucket.into(), resync_id: resync_id.into(), ..Default::default() }
}

fn counted(replicated: i64, failed: i64) -> TargetReplicationResyncStatus {
    TargetReplicationResyncStatus { replicated_count: replicated, replicated_size: replicated * 10, failed_size: failed * 5, bucket: "b1".into(), object: "o1".into(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_site_replication_that_is_off_keeps_no_resync_state() {
    let server = TestServer::start("sr-resync-off").await;
    let metrics = metrics_of(server.app);
    assert!(metrics.update_state(&status_of("peer-1", "r1", RESYNC_STARTED)).is_ok());
    metrics.inc_bucket(&server.app.repl, &options("r1", "b1"), RESYNC_COMPLETED);
    metrics.delete_bucket(&server.app.repl, "b1");
    metrics.update_metric(&server.app.repl, &counted(1, 0), "r1");
    assert!(metrics.status("peer-1").is_err() && metrics.report("peer-1").is_none());
    assert!(metrics.site_status(&server.app.repl, &server.objects(), "peer-1").await.is_err(), "site replication is not enabled");
    assert!(metrics.load(None).await.is_err(), "no object layer");
    metrics.load(Some(server.objects())).await.expect("nothing to load while the replication is off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_resync_of_a_peer_is_followed_from_its_start_to_its_end_while_site_replication_is_on() {
    let server = TestServer::start("sr-resync-on").await;
    let (app, objects) = (server.app, server.objects());
    let site = s3lite_site_repl::site_replication_system(&app.repl);
    *site.enabled.write() = true;
    let metrics = metrics_of(app);

    metrics.update_state(&status_of("peer-1", "r1", RESYNC_STARTED)).unwrap();
    assert!(metrics.update_state(&status_of("peer-1", "r1", ResyncStatusType::default())).is_ok(), "a status that says nothing is left alone");
    assert_eq!(metrics.status("peer-1").unwrap().resync_id, "r1");
    assert!(metrics.status("peer-2").is_err());

    // the buckets of the peer end one by one; a canceled bucket stays canceled
    metrics.update_metric(&app.repl, &counted(1, 0), "r1");
    metrics.update_metric(&app.repl, &counted(0, 2), "r1");
    metrics.inc_bucket(&app.repl, &options("r1", "b1"), RESYNC_COMPLETED);
    metrics.inc_bucket(&app.repl, &options("r1", "b2"), RESYNC_FAILED);
    metrics.inc_bucket(&app.repl, &options("r1", "b3"), RESYNC_CANCELED);
    metrics.inc_bucket(&app.repl, &options("r1", "b3"), RESYNC_COMPLETED);
    metrics.inc_bucket(&app.repl, &options("r1", "b4"), RESYNC_STARTED);
    metrics.inc_bucket(&app.repl, &options("unknown", "b1"), RESYNC_COMPLETED);
    let report = metrics.report("peer-1").expect("the report of the peer");
    assert_eq!((report.replicated_count, report.failed_count), (1, 1));
    assert_eq!(report.failed_buckets, vec!["b2".to_string()]);
    assert!(metrics.report("peer-2").is_none());

    // the state of a peer that has no status behind it is not reported and not saved
    metrics.rw_mutex.write().peer_resync_map.insert("peer-ghost".into(), ResyncState { resync_id: "gone".into(), ..Default::default() });
    assert!(metrics.report("peer-ghost").is_none());
    let ghosts = metrics_of(app);
    ghosts.rw_mutex.write().peer_resync_map.insert("peer-ghost".into(), ResyncState { resync_id: "gone".into(), ..Default::default() });
    ghosts.delete_bucket(&app.repl, "b1");

    // a status that is new is saved, one that changed is saved again, and what was saved is read back
    for handle in metrics.start_pending_saves() {
        handle.await.unwrap();
    }
    metrics.rw_mutex.write().peer_resync_map.remove("peer-ghost");
    metrics.delete_bucket(&app.repl, "b1");
    assert!(!metrics.status("peer-1").unwrap().bucket_statuses.contains_key("b1"), "a bucket that is deleted is no longer followed");
    assert!(metrics.start_pending_saves().is_empty(), "nothing changed since");
    let ended = status_of("peer-9", "r9", RESYNC_COMPLETED);
    metrics.update_state(&ended).unwrap();
    assert_eq!(load_site_resync_metadata(&objects, "peer-9").await.unwrap().resync_id, "r9");
    metrics.update_state(&status_of("peer-1", "r1", RESYNC_CANCELED)).unwrap();
    metrics.update_state(&status_of("peer-1", "r1", RESYNC_FAILED)).unwrap();
    assert_eq!(metrics.status("peer-1").unwrap().status, RESYNC_FAILED);
    assert!(metrics.site_status(&app.repl, &objects, "peer-1").await.is_ok(), "the status in memory");
    assert_eq!(metrics.site_status(&app.repl, &objects, "peer-9").await.unwrap().resync_id, "r9", "the status on the drives");
    assert_eq!(metrics.site_status(&app.repl, &objects, "peer-never").await.unwrap().resync_id, "", "a peer that never resynced has an empty status");
    // once a bucket was deleted from a status that finished it is not touched
    metrics.delete_bucket(&app.repl, "b2");
    *site.enabled.write() = false;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_state_is_saved_on_a_timer_while_site_replication_is_on_and_loaded_when_the_node_starts() {
    let server = TestServer::start("sr-resync-timer").await;
    let app = server.app;
    let site = s3lite_site_repl::site_replication_system(&app.repl);
    *site.enabled.write() = true;
    let metrics = Arc::new(metrics_of(app));
    metrics.update_state(&status_of("peer-1", "r1", RESYNC_STARTED)).unwrap();

    let ctx = Ctx::background().child();
    let saving = {
        let (metrics, ctx) = (metrics.clone(), ctx.clone());
        tokio::spawn(async move { metrics.save(&ctx).await })
    };
    tokio::time::sleep(Duration::from_secs(11)).await;
    ctx.cancel();
    saving.await.unwrap();
    assert_eq!(load_site_resync_metadata(&server.objects(), "peer-1").await.unwrap().resync_id, "r1", "the status was saved by the timer");

    let loading = Ctx::background().child();
    let canceler = loading.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        canceler.cancel();
    });
    metrics.init(&loading).await;
    *site.enabled.write() = false;
}

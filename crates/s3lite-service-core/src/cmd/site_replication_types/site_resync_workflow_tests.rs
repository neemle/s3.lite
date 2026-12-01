use super::site_topology_tests::SiteTopology;
use super::*;
use crate::admin_types;
use crate::cmd::memory_objects_tests::MemoryObjects;
use crate::cmd::{
    AppState, ObjectLayer, RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_PENDING, RESYNC_STARTED,
    ResyncOpts, ResyncStatusType, TargetReplicationResyncStatus,
};
use parking_lot::RwLock;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn loading_a_resync_distinguishes_a_missing_snapshot_from_damaged_or_unsupported_metadata() {
    let store = Arc::new(MemoryObjects::new("records"));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    let path = get_sr_resync_file_path("west");
    let missing = load_site_resync_metadata(&objects, "west").await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &s3lite_etcd::cmd::ConfigError::NotFound));

    let snapshot = snapshot("west", "weekly-backfill", RESYNC_STARTED);
    save_site_resync_metadata(&snapshot, &objects).await.unwrap();
    assert_eq!(load_site_resync_metadata(&objects, "west").await.unwrap().resync_id, snapshot.resync_id);
    let encoded = store.document(&path).unwrap();

    store.set_document(&path, encoded[..4].to_vec());
    assert_eq!(load_site_resync_metadata(&objects, "west").await.unwrap_err().to_string(), "site resync: no data");
    let mut wrong_format = encoded.clone();
    wrong_format[0] ^= 0xff;
    store.set_document(&path, wrong_format);
    assert!(load_site_resync_metadata(&objects, "west").await.unwrap_err().to_string().starts_with("resyncMeta: unknown format:"));
    let mut wrong_version = encoded.clone();
    wrong_version[2] ^= 0xff;
    store.set_document(&path, wrong_version);
    assert!(load_site_resync_metadata(&objects, "west").await.unwrap_err().to_string().starts_with("resyncMeta: unknown version:"));

    store.set_document(&path, encoded[..5].to_vec());
    let truncated = load_site_resync_metadata(&objects, "west").await.unwrap_err();
    assert_eq!(truncated.to_string(), "msgp: too few bytes left to read object");

    let unsupported = SiteResyncStatus { version: snapshot.version + 1, ..snapshot };
    save_site_resync_metadata(&unsupported, &objects).await.unwrap();
    assert_eq!(load_site_resync_metadata(&objects, "west").await.unwrap_err().to_string(), format!("unexpected resync meta version: {}", unsupported.version));
}

pub(super) fn replication_state(enabled: bool) -> (&'static AppState, Arc<dyn ObjectLayer>) {
    let app = Box::leak(Box::new(AppState::new()));
    let topology = SiteTopology {
        deployment_id: "east".into(),
        info: admin_types::SiteReplicationInfo {
            enabled,
            name: "east".into(),
            sites: if enabled {
                ["east", "west"]
                    .into_iter()
                    .map(|name| admin_types::PeerInfo {
                        deployment_id: name.into(),
                        name: name.into(),
                        ..Default::default()
                    })
                    .collect()
            } else {
                Vec::new()
            },
            ..Default::default()
        },
    };
    *app.repl.site_replication_sys.write() = Some(Arc::new(topology));
    let objects: Arc<dyn ObjectLayer> = Arc::new(MemoryObjects::new("records"));
    *app.infra.objects.write() = Some(objects.clone());
    (app, objects)
}

pub(super) fn metrics(app: &'static AppState) -> SiteResyncMetrics {
    SiteResyncMetrics {
        rw_mutex: RwLock::new(SiteResyncMetricsState::default()),
        repl: &app.repl,
        infra: &app.infra,
    }
}

pub(super) fn snapshot(deployment: &str, id: &str, status: ResyncStatusType) -> SiteResyncStatus {
    SiteResyncStatus {
        depl_id: deployment.into(),
        version: SITE_RESYNC_META_VERSION_V1.into(),
        status,
        bucket_statuses: HashMap::from([("records".into(), RESYNC_PENDING), ("photos".into(), RESYNC_PENDING)]),
        tot_buckets: 2,
        target_replication_resync_status: TargetReplicationResyncStatus {
            resync_id: id.into(),
            start_time: Timestamp::now(),
            last_update: Timestamp::now(),
            ..Default::default()
        },
    }
}

#[tokio::test]
async fn restoring_peer_progress_skips_missing_history_and_reports_a_damaged_snapshot() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let store = Arc::new(MemoryObjects::new("records"));
    let objects: Arc<dyn ObjectLayer> = store.clone();

    metrics.load(Some(objects.clone())).await.unwrap();
    assert!(metrics.report("west").is_none());

    store.set_document(&get_sr_resync_file_path("west"), vec![1, 2, 3]);
    let error = metrics.load(Some(objects)).await.unwrap_err();
    assert_eq!(error.to_string(), "site resync: no data");
    assert!(metrics.report("west").is_none());
}

#[tokio::test]
async fn the_previous_runs_save_acknowledgement_does_not_mark_the_new_run_saved() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let previous = snapshot("west", "previous-run", RESYNC_STARTED);
    metrics.update_state(&previous).unwrap();
    let mut writes = metrics.start_pending_saves();
    assert_eq!(writes.len(), 1);
    assert!(metrics.start_pending_saves().is_empty(), "the previous write is still pending");
    writes.pop().unwrap().await.unwrap();
    assert_eq!(load_site_resync_metadata(&objects, "west").await.unwrap().resync_id, previous.resync_id);

    let mut next = snapshot("west", "next-run", RESYNC_STARTED);
    next.last_update = previous.last_update;
    metrics.update_state(&next).unwrap();

    let mut writes = metrics.start_pending_saves();
    assert_eq!(writes.len(), 1);
    writes.pop().unwrap().await.unwrap();
    let saved = load_site_resync_metadata(&objects, "west").await.unwrap();
    assert_eq!(saved.resync_id, next.resync_id);
    assert_eq!(saved.last_update, next.last_update);
}

#[tokio::test]
async fn enabled_sites_restore_the_remote_snapshot_and_keep_newer_in_memory_progress() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let previous = snapshot("west", "nightly-backfill", RESYNC_STARTED);
    save_site_resync_metadata(&previous, &objects).await.unwrap();

    metrics.load(Some(objects.clone())).await.unwrap();
    assert!(metrics.report("east").is_none());
    let restored = metrics.site_status(&app.repl, &objects, "west").await.unwrap();
    assert_eq!(restored.resync_id, "nightly-backfill");
    assert_eq!(restored.status, RESYNC_STARTED);

    let completed = TargetReplicationResyncStatus {
        bucket: "records".into(),
        object: "audit.log".into(),
        replicated_count: 1,
        replicated_size: 160,
        ..Default::default()
    };
    metrics.update_metric(&app.repl, &completed, &restored.resync_id);
    metrics.load(Some(objects.clone())).await.unwrap();
    let active = metrics.report("west").unwrap();
    assert_eq!((active.replicated_count, active.replicated_size), (1, 160));
    assert_eq!(active.object, "audit.log");

    let unknown = metrics
        .site_status(&app.repl, &objects, "untracked-peer")
        .await
        .unwrap();
    assert!(unknown.resync_id.is_empty());
}

#[tokio::test]
async fn the_startup_resync_loader_stays_available_until_shutdown_after_loading_the_snapshot() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let saved = snapshot("west", "overnight-run", RESYNC_STARTED);
    save_site_resync_metadata(&saved, &objects).await.unwrap();

    let ctx = Ctx::background().child();
    let mut loader = std::pin::pin!(metrics.init(&ctx));
    assert!(futures::poll!(&mut loader).is_pending());
    assert_eq!(metrics.report("west").unwrap().resync_id, "overnight-run");

    metrics.delete_bucket(&app.repl, "records");
    let status = metrics.site_status(&app.repl, &objects, "west").await.unwrap();
    assert!(!status.bucket_statuses.contains_key("records"));
    assert_eq!(status.bucket_statuses["photos"], RESYNC_PENDING);
    ctx.cancel();
    loader.await;
}

#[tokio::test]
async fn a_node_without_site_replication_does_not_load_or_report_resyncs() {
    let (app, objects) = replication_state(false);
    let metrics = metrics(app);
    metrics.load(Some(objects.clone())).await.unwrap();
    metrics
        .update_state(&snapshot("west", "nightly-backfill", RESYNC_STARTED))
        .unwrap();
    metrics.inc_bucket(&app.repl, &ResyncOpts::default(), RESYNC_CANCELED);
    metrics.delete_bucket(&app.repl, "records");
    metrics.update_metric(&app.repl, &TargetReplicationResyncStatus::default(), "nightly-backfill");
    assert!(metrics.rw_mutex.read().resync_status.is_empty());
    assert!(metrics.report("west").is_none());
    let error = metrics.site_status(&app.repl, &objects, "west").await.unwrap_err();
    assert_eq!(error.to_string(), ERR_SR_NOT_ENABLED.to_string());
}

#[test]
fn site_resync_reports_bucket_failures_and_preserves_canceled_buckets() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let started = snapshot("west", "nightly-backfill", RESYNC_STARTED);
    metrics.update_state(&started).unwrap();
    let records = ResyncOpts {
        bucket: "records".into(),
        resync_id: started.resync_id.clone(),
        ..Default::default()
    };
    let photos = ResyncOpts {
        bucket: "photos".into(),
        resync_id: started.resync_id.clone(),
        ..Default::default()
    };
    metrics.inc_bucket(&app.repl, &records, RESYNC_FAILED);
    let failed_object = TargetReplicationResyncStatus {
        bucket: "records".into(),
        object: "audit.log".into(),
        failed_size: 160,
        ..Default::default()
    };
    metrics.update_metric(&app.repl, &failed_object, &started.resync_id);
    let report = metrics.report("west").unwrap();
    assert_eq!((report.failed_count, report.failed_size), (1, 160));
    assert_eq!(report.failed_buckets, ["records"]);

    let canceled = SiteResyncStatus {
        status: RESYNC_CANCELED,
        ..started
    };
    metrics.update_state(&canceled).unwrap();
    metrics.inc_bucket(&app.repl, &photos, RESYNC_COMPLETED);
    let final_status = metrics.status("west").unwrap();
    assert_eq!(final_status.status, RESYNC_CANCELED);
    assert_eq!(final_status.bucket_statuses["photos"], RESYNC_CANCELED);
    assert_eq!(final_status.bucket_statuses["records"], RESYNC_FAILED);
}

#[test]
fn cancelling_a_bucket_ends_the_resync_and_discards_later_reports_for_that_bucket() {
    let (app, _) = replication_state(true);
    let metrics = metrics(app);
    let started = snapshot("west", "weekly-resync", RESYNC_STARTED);
    metrics.update_state(&started).unwrap();
    let records = ResyncOpts { bucket: "records".into(), resync_id: started.resync_id.clone(), ..Default::default() };

    metrics.inc_bucket(&app.repl, &records, RESYNC_CANCELED);
    metrics.inc_bucket(&app.repl, &records, RESYNC_COMPLETED);

    let status = metrics.status("west").unwrap();
    assert_eq!(status.status, RESYNC_CANCELED);
    assert_eq!(status.bucket_statuses["records"], RESYNC_CANCELED);
    assert_eq!(status.bucket_statuses["photos"], RESYNC_PENDING);
}

#[tokio::test]
async fn site_status_reads_disk_before_the_startup_loader_has_published_the_snapshot() {
    let (app, objects) = replication_state(true);
    let metrics = metrics(app);
    let saved = snapshot("west", "last-resync", RESYNC_COMPLETED);
    save_site_resync_metadata(&saved, &objects).await.unwrap();
    assert!(metrics.report("west").is_none());

    let status = metrics.site_status(&app.repl, &objects, "west").await.unwrap();
    assert_eq!(status.resync_id, "last-resync");
    assert_eq!(status.status, RESYNC_COMPLETED);
}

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

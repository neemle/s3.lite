//! The in-memory resync status of a site: how the resync of the buckets moves it, on a site without an object layer.

use s3lite_service_core::cmd::AppState;
use std::collections::HashMap;
use s3lite_service_core::cmd::RESYNC_CANCELED;
use s3lite_service_core::cmd::RESYNC_COMPLETED;
use s3lite_service_core::cmd::RESYNC_FAILED;
use s3lite_service_core::cmd::RESYNC_PENDING;
use s3lite_service_core::cmd::RESYNC_STARTED;
use s3lite_service_core::cmd::ResyncOpts;
use s3lite_service_core::cmd::ResyncStatusType;
use crate::SiteResyncMetrics;
use crate::SiteResyncMetricsState;
use crate::SiteResyncStatus;
use s3lite_service_core::cmd::SrDeps;
use s3lite_service_core::cmd::TargetReplicationResyncStatus;
use crate::site_resync_status;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
fn site(enabled: bool) -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.repl.site_replication_sys.set_deps(SrDeps::of(app));
    *app.repl.site_replication_sys.enabled.write() = enabled;
    app
}

fn metrics(app: &'static AppState) -> SiteResyncMetrics {
    SiteResyncMetrics { rw_mutex: parking_lot::RwLock::new(SiteResyncMetricsState::default()), repl: &app.repl, infra: &app.infra }
}

fn resync(deployment_id: &str, resync_id: &str, status: ResyncStatusType, buckets: &[(&str, ResyncStatusType)]) -> SiteResyncStatus {
    let mut resync = SiteResyncStatus { status, depl_id: deployment_id.to_string(), tot_buckets: buckets.len() as i32, ..Default::default() };
    resync.bucket_statuses = buckets.iter().map(|(bucket, state)| ((*bucket).to_string(), *state)).collect();
    resync.resync_id = resync_id.to_string();
    resync
}

fn options(resync_id: &str, bucket: &str) -> ResyncOpts {
    ResyncOpts { bucket: bucket.to_string(), resync_id: resync_id.to_string(), ..Default::default() }
}

#[test]
fn a_started_resync_is_known_by_its_peer_and_reported() {
    let app = site(true);
    let metrics = metrics(app);
    assert!(metrics.report("dep-2").is_none());
    assert!(metrics.status("dep-2").is_err());
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &[("photos", RESYNC_FAILED), ("tapes", RESYNC_PENDING)])).unwrap();
    assert_eq!(metrics.status("dep-2").unwrap().resync_id, "id-1");
    let report = metrics.report("dep-2").unwrap();
    assert_eq!((report.resync_id.as_str(), report.num_buckets), ("id-1", 2));
    assert_eq!(report.failed_buckets, ["photos".to_string()]);
}

#[test]
fn a_site_without_a_setup_keeps_no_resync_state() {
    let app = site(false);
    let metrics = metrics(app);
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &[])).unwrap();
    metrics.inc_bucket(&app.repl, &options("id-1", "photos"), RESYNC_COMPLETED);
    metrics.delete_bucket(&app.repl, "photos");
    metrics.update_metric(&app.repl, &TargetReplicationResyncStatus::default(), "id-1");
    assert!(metrics.status("dep-2").is_err());
}

#[test]
fn a_finished_resync_updates_the_known_status_and_cancels_what_did_not_run() {
    let app = site(true);
    let metrics = metrics(app);
    let buckets = [("photos", RESYNC_COMPLETED), ("tapes", RESYNC_PENDING), ("logs", RESYNC_STARTED)];
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &buckets)).unwrap();
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_CANCELED, &buckets)).unwrap();
    let status = metrics.status("dep-2").unwrap();
    assert_eq!(status.status, RESYNC_CANCELED);
    assert_eq!(status.bucket_statuses["photos"], RESYNC_COMPLETED);
    assert_eq!((status.bucket_statuses["tapes"], status.bucket_statuses["logs"]), (RESYNC_CANCELED, RESYNC_CANCELED));
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_PENDING, &[])).unwrap();
    assert_eq!(metrics.status("dep-2").unwrap().status, RESYNC_CANCELED, "a status that is neither started nor finished changes nothing");
}

#[test]
fn a_finished_resync_that_nobody_knew_needs_the_object_layer_to_be_saved() {
    let metrics = metrics(site(true));
    assert!(metrics.update_state(&resync("dep-2", "id-9", RESYNC_COMPLETED, &[])).is_err());
}

#[test]
fn the_buckets_of_a_resync_move_its_status() {
    let app = site(true);
    let metrics = metrics(app);
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &[("photos", RESYNC_PENDING), ("tapes", RESYNC_PENDING)])).unwrap();
    metrics.inc_bucket(&app.repl, &options("unknown", "photos"), RESYNC_COMPLETED);
    metrics.inc_bucket(&app.repl, &options("id-1", "photos"), RESYNC_COMPLETED);
    assert_eq!(metrics.status("dep-2").unwrap().status, RESYNC_STARTED);
    metrics.inc_bucket(&app.repl, &options("id-1", "tapes"), RESYNC_FAILED);
    assert_eq!(metrics.status("dep-2").unwrap().status, RESYNC_FAILED);
    metrics.inc_bucket(&app.repl, &options("id-1", "tapes"), RESYNC_PENDING);
    assert_eq!(metrics.status("dep-2").unwrap().bucket_statuses["tapes"], RESYNC_FAILED);
}

#[test]
fn a_canceled_bucket_cancels_the_resync_and_stays_canceled() {
    let app = site(true);
    let metrics = metrics(app);
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &[("photos", RESYNC_PENDING)])).unwrap();
    metrics.inc_bucket(&app.repl, &options("id-1", "photos"), RESYNC_CANCELED);
    assert_eq!(metrics.status("dep-2").unwrap().status, RESYNC_CANCELED);
    metrics.inc_bucket(&app.repl, &options("id-1", "photos"), RESYNC_COMPLETED);
    assert_eq!(metrics.status("dep-2").unwrap().bucket_statuses["photos"], RESYNC_CANCELED);
}

#[test]
fn a_deleted_bucket_leaves_the_running_resyncs_but_not_the_finished_ones() {
    let app = site(true);
    let metrics = metrics(app);
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &[("photos", RESYNC_PENDING), ("tapes", RESYNC_PENDING)])).unwrap();
    metrics.delete_bucket(&app.repl, "photos");
    assert!(!metrics.status("dep-2").unwrap().bucket_statuses.contains_key("photos"));
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_FAILED, &[])).unwrap();
    metrics.delete_bucket(&app.repl, "tapes");
    assert!(metrics.status("dep-2").unwrap().bucket_statuses.contains_key("tapes"));
    metrics.delete_bucket(&app.repl, "nothing-known");
}

#[test]
fn the_counts_of_a_resync_follow_the_objects() {
    let app = site(true);
    let metrics = metrics(app);
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &[("photos", RESYNC_PENDING)])).unwrap();
    let done = TargetReplicationResyncStatus { replicated_count: 1, replicated_size: 10, bucket: "photos".to_string(), object: "a".to_string(), ..Default::default() };
    metrics.update_metric(&app.repl, &done, "id-1");
    let failed = TargetReplicationResyncStatus { failed_size: 5, bucket: "photos".to_string(), object: "b".to_string(), ..Default::default() };
    metrics.update_metric(&app.repl, &failed, "id-1");
    let report = metrics.report("dep-2").unwrap();
    assert_eq!((report.replicated_count, report.replicated_size, report.failed_count, report.failed_size), (1, 10, 1, 5));
    assert_eq!(report.object, "b");
}

#[test]
fn the_status_of_a_site_resync_follows_its_buckets() {
    let states = |list: &[ResyncStatusType]| list.iter().enumerate().map(|(index, state)| (format!("b{index}"), *state)).collect::<HashMap<_, _>>();
    assert_eq!(site_resync_status(RESYNC_CANCELED, &states(&[RESYNC_COMPLETED])), RESYNC_CANCELED, "a canceled resync stays canceled");
    assert_eq!(site_resync_status(RESYNC_STARTED, &states(&[RESYNC_COMPLETED, RESYNC_COMPLETED])), RESYNC_COMPLETED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &states(&[RESYNC_COMPLETED, RESYNC_FAILED])), RESYNC_FAILED);
    assert_eq!(site_resync_status(RESYNC_STARTED, &states(&[RESYNC_COMPLETED, RESYNC_PENDING])), RESYNC_STARTED);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_object_layer_nothing_is_loaded_and_nothing_is_saved() {
    let app = site(true);
    let metrics = metrics(app);
    metrics.update_state(&resync("dep-2", "id-1", RESYNC_STARTED, &[("photos", RESYNC_PENDING)])).unwrap();
    assert!(metrics.load(None).await.is_err());
    metrics.rw_mutex.write().resync_status.get_mut("id-1").unwrap().last_update = utc_now();
    let handles = metrics.start_pending_saves();
    assert_eq!(handles.len(), 1);
    for handle in handles {
        handle.await.unwrap();
    }
    assert!(metrics.start_pending_saves().is_empty(), "saved, and not changed since");
}

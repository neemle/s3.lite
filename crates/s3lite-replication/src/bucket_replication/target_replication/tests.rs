use super::*;
use crate::bucket_replication::bucket_config_doubles_tests::{with_bucket_configs, BucketConfigs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::target_workflow_tests::app_with_events;
use s3lite_kernel::domain::kernel::global_context::cancel_global_context;
use s3lite_types::reloc::usage::DeletedObject;

fn with(entries: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo { user_defined: entries.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

#[test]
fn a_retention_is_removed_when_the_lock_keys_are_empty_or_only_the_stamp_of_the_removal_is_left() {
    let stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    assert!(!retention_removed_at_source(&with(&[])), "an object without any lock");
    assert!(retention_removed_at_source(&with(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "")])), "a mode that was emptied");
    assert!(retention_removed_at_source(&with(&[(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "")])), "a date that was emptied");
    assert!(retention_removed_at_source(&with(&[(stamp.as_str(), "2024-01-02T03:04:05Z")])), "the stamp alone is a removal that arrived by replication");
    assert!(retention_removed_at_source(&with(&[(stamp.as_str(), "2024-01-02T03:04:05Z"), (xhttp::AMZ_OBJECT_LOCK_MODE, "")])));
    assert!(!retention_removed_at_source(&with(&[(stamp.as_str(), "2024-01-02T03:04:05Z"), (xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")])), "a retention that was set");
    assert!(!retention_removed_at_source(&with(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")])));
}

#[test]
fn the_deletes_of_a_resync_go_nowhere_without_targets_to_resync_or_without_a_pool() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let deletion = DeletedObjectReplicationInfo::default();
    queue_replicate_deletes_wrapper(&app.repl, deletion.clone(), ResyncDecision::default());
    let targets = HashMap::from([("arn:a".to_string(), ResyncTargetDecision { replicate: true, ..Default::default() }), ("arn:b".to_string(), ResyncTargetDecision::default())]);
    queue_replicate_deletes_wrapper(&app.repl, deletion, ResyncDecision { targets: Some(targets) });
}

#[test]
fn a_pool_starts_with_the_worker_counts_of_its_priority() {
    assert_eq!(workers_of_priority("fast"), (WORKER_MAX_LIMIT, MRF_WORKER_MAX_LIMIT));
    assert_eq!(workers_of_priority("slow"), (WORKER_MIN_LIMIT, MRF_WORKER_MIN_LIMIT));
    assert_eq!(workers_of_priority("auto"), (WORKER_AUTO_DEFAULT, MRF_WORKER_AUTO_DEFAULT));
    assert_eq!(capped(10, 4), 4);
    assert_eq!(capped(3, 4), 3);
    assert_eq!(capped(10, 0), 10);
}

#[test]
fn copying_metadata_keeps_unrelated_fields_and_only_allocates_to_remove_replication_status() {
    use std::borrow::Cow;

    let key = xhttp::AMZ_BUCKET_REPLICATION_STATUS;
    let mut source = HashMap::from([("Content-Type".to_string(), "text/csv".to_string())]);
    let copy = filter_replication_status_metadata(&source);
    assert!(matches!(copy, Cow::Borrowed(map) if std::ptr::eq(map, &source)));

    source.insert(key.to_string(), "COMPLETED".to_string());
    let copy = filter_replication_status_metadata(&source);
    assert!(matches!(copy, Cow::Owned(_)));
    assert_eq!(copy.len(), 1);
    assert_eq!(copy["Content-Type"], "text/csv");
    assert_eq!(source[key], "COMPLETED");
}

#[test]
fn purge_statistics_preserve_status_except_for_the_legacy_success_spelling() {
    for (purge, expected) in [
        (replication::VERSION_PURGE_COMPLETE.clone(), replication::COMPLETED.clone()),
        (replication::VERSION_PURGE_PENDING.clone(), replication::PENDING.clone()),
        (replication::VERSION_PURGE_FAILED.clone(), replication::FAILED.clone()),
        (VersionPurgeStatusType::default(), replication::StatusType::default()),
    ] {
        assert_eq!(purge_replication_status(purge), expected);
    }
}

#[tokio::test]
async fn suspended_versions_and_forwarded_requests_have_no_proxy_targets() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    for options in [
        ObjectOptions { version_suspended: true, ..Default::default() },
        ObjectOptions { proxy_request: true, ..Default::default() },
        ObjectOptions { proxy_header_set: true, ..Default::default() },
    ] {
        let targets = get_proxy_targets(app, &ctx, "reports", "summary.csv", &options).await;
        assert!(targets.targets.is_empty());
    }
}

#[tokio::test]
async fn a_head_without_a_proxy_target_returns_an_empty_response() {
    let app = AppState::new();
    let ctx = Ctx::background();
    for proxy_request in [false, true] {
        let options = ObjectOptions { proxy_request, ..Default::default() };
        let targets = admin_types::BucketTargets::default();
        let request = ProxyRequest { ctx: &ctx, bucket: "reports", object: "summary.csv", options: &options, targets: &targets };
        let (object, result) = proxy_head_to_replication_target(&app.repl, &request, None).await;
        assert!(object.name.is_empty());
        assert!(object.version_id.is_empty());
        assert!(!result.proxy);
        assert!(result.err.is_none());
    }
}

/// The queued creation of a delete marker at a replica, aimed at the version `version` of the source.
fn queued_creation(version: &str) -> DeletedObjectReplicationInfo {
    DeletedObjectReplicationInfo {
        bucket: "reports".into(),
        deleted_object: DeletedObject { object_name: "november.csv".into(), delete_marker_version_id: version.into(), ..Default::default() },
        ..Default::default()
    }
}

/// A node whose source holds `info` under the name the queued creation refers to.
fn creation_node(objects: &Arc<SourceObjects>) -> &'static AppState {
    let (app, _) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    with_replication_state(app);
    objects.store(ObjectInfo { bucket: "reports".into(), name: "november.csv".into(), ..Default::default() }, b"");
    app
}

#[tokio::test]
async fn a_queued_creation_is_stale_when_the_source_no_longer_holds_the_marker_it_offers() {
    let objects = Arc::new(SourceObjects::default());
    objects.missing_versions.lock().unwrap().insert("november.csv".to_string());
    let app = creation_node(&objects);

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_STALE, "the version is not there at all: the replica must not be given a marker the source dropped");
}

#[tokio::test]
async fn a_queued_creation_is_stale_when_the_version_at_the_source_is_no_longer_a_marker() {
    let objects = Arc::new(SourceObjects::default());
    let app = creation_node(&objects);

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_STALE, "a plain version is not a marker: creating one at the replica would invent it there");
}

/// The object the queued marker belonged to is gone from the source altogether, which is a different
/// answer of the object layer than a single missing version: the creation is stale either way.
#[tokio::test]
async fn a_queued_creation_is_stale_when_the_object_of_the_marker_is_gone_from_the_source() {
    let objects = Arc::new(SourceObjects::default());
    let app = creation_node(&objects);
    objects.objects.lock().unwrap().remove("november.csv");

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_STALE, "nothing here holds the object any more, so the replica is not given a marker for it");
}

#[tokio::test]
async fn a_marker_the_source_is_already_purging_is_not_created_at_a_replica_again() {
    let objects = Arc::new(SourceObjects::default());
    let app = creation_node(&objects);
    objects.objects.lock().unwrap().get_mut("november.csv").unwrap().delete_marker = true;
    objects.objects.lock().unwrap().get_mut("november.csv").unwrap().version_purge_status = replication::VERSION_PURGE_PENDING.clone();

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_STALE, "the purge of the marker is already on its way to the replica; a creation after it would undo the purge");
}

#[tokio::test]
async fn a_marker_the_source_holds_and_has_not_purged_is_still_current() {
    let objects = Arc::new(SourceObjects::default());
    let app = creation_node(&objects);
    objects.objects.lock().unwrap().get_mut("november.csv").unwrap().delete_marker = true;

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_CURRENT);
}

#[tokio::test]
async fn a_version_the_source_refuses_to_read_because_its_versioning_is_suspended_is_no_marker() {
    let objects = Arc::new(SourceObjects::default());
    objects.suspended_versions.lock().unwrap().insert("november.csv".to_string());
    let app = creation_node(&objects);

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_STALE, "a suspended version is not a marker the replica is missing, and a refusal to read it is not a reason to retry forever");
}

/// The source refuses the read of the version and still describes it: the description names a
/// marker that is not being purged, so the queued creation addresses a marker that is current here.
#[tokio::test]
async fn a_marker_the_source_describes_although_it_refuses_the_read_is_still_current() {
    let objects = Arc::new(SourceObjects::default());
    let app = creation_node(&objects);
    objects.objects.lock().unwrap().get_mut("november.csv").unwrap().delete_marker = true;
    objects.refused_markers.lock().unwrap().insert("november.csv".to_string());

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_CURRENT, "the refusal still names the marker of the queue, and a refusal is not an absence");
}

#[tokio::test]
async fn a_source_that_cannot_answer_is_no_proof_that_the_marker_is_gone() {
    let objects = Arc::new(SourceObjects::default());
    objects.unreadable.lock().unwrap().insert("november.csv".to_string());
    let app = creation_node(&objects);

    let state = delete_marker_creation_state(&app.buckets, &Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &queued_creation("v-1")).await;
    assert_eq!(state, CREATION_UNVERIFIED, "the caller has to try again instead of dropping a creation that may still be wanted");
}

/// The replication background of a node that is already going down while it starts: the pool and the
/// statistics are installed, every routine the startup spawned ends with the context it was given, and
/// the node does no work on the drives at all.
#[tokio::test]
async fn a_node_that_starts_replication_while_it_is_already_going_down_ends_every_routine_it_spawned() {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    let objects = Arc::new(SourceObjects::default());
    let ctx = Ctx::background();
    ctx.cancel();

    init_background_replication(app, ctx, objects.clone() as Arc<dyn ObjectLayer>);
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }

    assert!(app.repl.scheduling.clone().is_some(), "the startup installs the ILM and heal hooks of the replication");
    let pool = app.repl.pool_now().expect("the startup installs the pool of the replication workers");
    assert!(!pool.workers.read().is_empty(), "the pool came up with the workers of the configured priority");
    assert!(!pool.lrgworkers.read().is_empty(), "and with a worker for the large transfers");
    assert!(pool.mrf_save.sender.is_closed(), "the routine that saves the failed objects closed its queue when the context ended");
    assert!(pool.mrf_stop.receiver.lock().await.try_recv().is_ok(), "and told the workers of the failed objects to stop");
    assert!(
        objects.reads.lock().unwrap().is_empty() && objects.uploads.lock().unwrap().is_empty() && objects.written.lock().unwrap().is_empty() && objects.deletes.lock().unwrap().is_empty() && objects.walks.lock().unwrap().is_empty(),
        "a node that is already going down does no replication work on the drives"
    );
}

/// The routine that tracks the moving averages of the transfer rates is a loop: it is not stopped by
/// the context it was started with but ends by itself when the server is asked to shut down. Cancelling
/// the process-wide context is a side effect for every other test of this binary, so the case runs in a
/// child process that re-invokes exactly this test.
#[tokio::test]
async fn the_statistics_routine_of_the_replication_ends_when_the_server_is_asked_to_shut_down() {
    const CHILD: &str = "S3LITE_REPLICATION_UNIT_TEST_SHUTDOWN";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "bucket_replication::target_replication::tests::the_statistics_routine_of_the_replication_ends_when_the_server_is_asked_to_shut_down", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        assert!(output.status.success(), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        assert!(stdout.contains("1 passed"), "{stdout}");
        return;
    }

    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::default());
    let objects = Arc::new(SourceObjects::default());

    let stats_routine = init_background_replication(app, GLOBAL_CONTEXT.clone(), objects.clone() as Arc<dyn ObjectLayer>);
    assert!(!GLOBAL_CONTEXT.is_cancelled(), "the server is still up when the replication starts");

    cancel_global_context();
    tokio::time::timeout(std::time::Duration::from_secs(10), stats_routine)
        .await
        .expect("the statistics routine returns by itself once the server is asked to shut down")
        .expect("the statistics routine ends without a panic");
}

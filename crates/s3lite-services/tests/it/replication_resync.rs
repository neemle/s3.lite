//! Resyncing a bucket to a replication target, resuming a resync after a restart, the difference between a bucket and its
//! target, and the checks that refuse a replication request.
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::ReplicationStateSlots;
use s3lite_replication::bucket_replication::{
    MustReplicateOptions, ReplicationPool, get_replication_diff, load_bucket_resync_metadata,
    must_replicate, queue_replication_heal,
};
use s3lite_replication::bucket_replication_utils::BucketReplicationResyncStatus;
use s3lite_replication::replication_ports::ReplicationSlots;
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO, save_config};
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, NotificationTargets, ReplicationResync, SiteResyncControl,
};
use s3lite_service_core::cmd::replication_types::{
    RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_STARTED, ResyncOpts,
    TargetReplicationResyncStatus,
};
use s3lite_types::cmd::ObjectInfo;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::replication::{Replication, SOURCE, eventually};
use crate::support::TestServer;
use s3lite_admin_types as admin_types;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

fn in_a_day() -> Timestamp {
    Timestamp(chrono::Utc::now() + chrono::Duration::days(1))
}

async fn pool_of(replication: &Replication) -> Arc<ReplicationPool> {
    replication.server.app.repl.pool().await.expect("the replication pool")
}

fn options(replication: &Replication, resync_id: &str) -> ResyncOpts {
    ResyncOpts { bucket: SOURCE.to_string(), arn: replication.arn.clone(), resync_id: resync_id.to_string(), resync_before: in_a_day() }
}

fn status_of(replication: &Replication, pool: &ReplicationPool) -> Option<TargetReplicationResyncStatus> {
    pool.resyncer.status_map.lock().get(SOURCE).and_then(|status| status.targets_map.get(&replication.arn)).cloned()
}

/// Waits until the resync with the ID has ended and returns its status.
async fn finished_resync(replication: &Replication, pool: &ReplicationPool, resync_id: &str) -> TargetReplicationResyncStatus {
    let mut last = None;
    eventually("the end of the resync", || {
        last = status_of(replication, pool).filter(|status| status.resync_id == resync_id && [RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_CANCELED].contains(&status.resync_status));
        last.is_some()
    })
    .await;
    last.unwrap()
}

/// Objects of the source that the replication has not seen: stored without handing them to it.
async fn store_unreplicated(replication: &Replication, names: &[&str]) {
    for name in names {
        replication.server.put_object(SOURCE, name, format!("data of {name}").as_bytes()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resync_sends_the_versions_and_delete_markers_the_target_does_not_have() {
    let replication = Replication::start("resync-all").await;
    store_unreplicated(&replication, &["a", "dir/b", "gone"]).await;
    ObjectLayer::delete_object(&*replication.server.objects(), &Ctx::background(), SOURCE, "gone", ObjectOptions { versioned: true, ..Default::default() }).await.expect("a delete marker");
    let pool = pool_of(&replication).await;

    pool.start_resync(&Ctx::background(), replication.server.objects(), options(&replication, "first")).await.expect("start");
    let status = finished_resync(&replication, &pool, "first").await;
    assert_eq!(status.resync_status, RESYNC_COMPLETED);
    assert_eq!(status.failed_count, 0);
    assert!(status.replicated_count >= 3, "{status:?}");
    assert_eq!(replication.remote.latest("a").unwrap().data, b"data of a");
    assert_eq!(replication.remote.latest("dir/b").unwrap().data, b"data of dir/b");
    assert!(replication.remote.versions("gone").last().is_some_and(|version| version.delete_marker), "the delete marker follows the data");

    // the status is on the drives, and a second resync has nothing left to send
    let stored = load_bucket_resync_metadata(&Ctx::background(), SOURCE, replication.server.objects()).await.unwrap();
    assert_eq!(stored.targets_map[&replication.arn].resync_status, RESYNC_COMPLETED);
    pool.start_resync(&Ctx::background(), replication.server.objects(), options(&replication, "second")).await.expect("restart");
    let second = finished_resync(&replication, &pool, "second").await;
    assert_eq!(second.replicated_count, 0, "{second:?}");

    pool.delete_resync_metadata(&Ctx::background(), SOURCE).await;
    assert!(status_of(&replication, &pool).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_the_target_refuses_is_counted_as_failed_by_the_resync() {
    let replication = Replication::start("resync-fail").await;
    store_unreplicated(&replication, &["ok", "broken"]).await;
    replication.remote.fail_always("PUT", "/dst/broken", 403, "AccessDenied");
    let pool = pool_of(&replication).await;
    let mut trace = {
        let (sender, receiver) = tokio::sync::mpsc::channel(16);
        replication.server.app.tele.trace.subscribe(admin_types::TRACE_REPLICATION_RESYNC, sender, tokio_util::sync::CancellationToken::new(), None).expect("subscribed");
        receiver
    };

    pool.start_resync(&Ctx::background(), replication.server.objects(), options(&replication, "failing")).await.expect("start");
    let status = finished_resync(&replication, &pool, "failing").await;
    assert_eq!(status.failed_count, 1, "{status:?}");
    assert_eq!(status.replicated_count, 1, "{status:?}");
    assert!(replication.remote.latest("ok").is_some() && replication.remote.latest("broken").is_none());
    let mut traced = Vec::new();
    while let Ok(entry) = trace.try_recv() {
        traced.push((entry.path, entry.error));
    }
    assert!(traced.iter().any(|(path, error)| path.contains("broken") && !error.is_empty()), "{traced:?}");
    assert!(traced.iter().any(|(path, error)| path.contains("/ok") && error.is_empty()), "{traced:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resync_that_cannot_start_says_why() {
    let replication = Replication::start("resync-refused").await;
    let (ctx, objects) = (Ctx::background(), replication.server.objects());
    let pool = pool_of(&replication).await;
    let refused = |resync: ResyncOpts| {
        let (ctx, objects, pool) = (ctx.clone(), objects.clone(), pool.clone());
        async move { pool.start_resync(&ctx, objects, resync).await.unwrap_err().to_string() }
    };
    assert!(refused(ResyncOpts { bucket: String::new(), ..options(&replication, "x") }).await.contains("bucket name is empty"));
    assert!(refused(ResyncOpts { arn: String::new(), ..options(&replication, "x") }).await.contains("ARN specified for resync is empty"));
    assert!(refused(ResyncOpts { arn: "arn:minio:replication::unknown:dst".to_string(), ..options(&replication, "x") }).await.contains("not found in replication config"));
    replication.server.make_bucket("plain").await;
    assert!(!refused(ResyncOpts { bucket: "plain".to_string(), ..options(&replication, "x") }).await.is_empty(), "a bucket without a replication configuration");

    // a resync that has not ended is not started again
    pool.resyncer.status_map.lock().insert(SOURCE.to_string(), BucketReplicationResyncStatus {
        targets_map: std::collections::HashMap::from([(replication.arn.clone(), TargetReplicationResyncStatus { resync_id: "busy".to_string(), resync_status: RESYNC_STARTED, ..Default::default() })]),
        ..Default::default()
    });
    assert!(refused(options(&replication, "again")).await.contains("already in progress"));
    pool.delete_resync_metadata(&ctx, SOURCE).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resync_that_was_running_at_shutdown_goes_on_after_the_object_it_had_reached() {
    let replication = Replication::start("resync-resume").await;
    store_unreplicated(&replication, &["a", "b", "c"]).await;
    let (ctx, objects) = (Ctx::background(), replication.server.objects());
    let pool = pool_of(&replication).await;

    // the status the drives hold after a stop in the middle of the resync: it had reached "b"
    let interrupted = BucketReplicationResyncStatus {
        version: 1,
        targets_map: std::collections::HashMap::from([(replication.arn.clone(), TargetReplicationResyncStatus {
            resync_id: "interrupted".to_string(),
            resync_status: RESYNC_STARTED,
            resync_before_date: in_a_day(),
            start_time: Timestamp::now(),
            object: "b".to_string(),
            bucket: SOURCE.to_string(),
            ..Default::default()
        })]),
        id: 1,
        last_update: Timestamp::now(),
    };
    let mut file = vec![1u8, 0, 1, 0];
    file = interrupted.marshal_msg(file).unwrap();
    save_config(&ctx, &objects, &format!("buckets/{SOURCE}/.replication/resync.bin"), &file).await.unwrap();
    pool.delete_resync_metadata(&ctx, SOURCE).await;
    pool.resyncer.status_map.lock().remove(SOURCE);

    pool.init_resync(&ctx, vec![SOURCE.to_string(), "no-such-bucket".to_string()], Some(objects)).expect("the routine starts");
    let status = finished_resync(&replication, &pool, "interrupted").await;
    assert_eq!(status.resync_status, RESYNC_COMPLETED);
    assert!(replication.remote.latest("a").is_none(), "the objects before the one it had reached were done");
    assert!(replication.remote.latest("b").is_some() && replication.remote.latest("c").is_some());
    assert!(pool.init_resync(&ctx, Vec::new(), None).is_err(), "without an object layer there is nothing to load");
}

/// The replication difference of the source bucket, sorted by object name.
async fn sorted_diff(replication: &Replication, ctx: &Ctx, opts: admin_types::ReplDiffOpts) -> Vec<admin_types::DiffInfo> {
    let mut receiver = get_replication_diff(replication.server.app, ctx, replication.server.objects(), SOURCE, opts).await.expect("the difference");
    let mut found = Vec::new();
    while let Some(info) = receiver.recv().await {
        found.push(info);
    }
    found.sort_by(|left, right| left.object.cmp(&right.object));
    found
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_difference_lists_the_objects_the_target_does_not_have_and_those_it_refused() {
    let replication = Replication::start("diff").await;
    replication.put("done", &[1u8; 100]).await;
    replication.wait_for_status("done", "COMPLETED").await;
    replication.remote.fail_always("PUT", "/dst/failed", 403, "AccessDenied");
    replication.put("failed", &[2u8; 100]).await;
    replication.wait_for_status("failed", "FAILED").await;
    store_unreplicated(&replication, &["waiting", "dir/waiting-too"]).await;
    let (ctx, objects) = (Ctx::background(), replication.server.objects());

    let missing = sorted_diff(&replication, &ctx, admin_types::ReplDiffOpts::default()).await;
    assert_eq!(missing.iter().map(|info| info.object.as_str()).collect::<Vec<_>>(), ["dir/waiting-too", "failed", "waiting"]);
    assert_eq!(missing[1].targets[&replication.arn].replication_status, "FAILED");
    let verbose = sorted_diff(&replication, &ctx, admin_types::ReplDiffOpts { verbose: true, ..Default::default() }).await;
    assert!(verbose.len() >= missing.len());
    let under_prefix = sorted_diff(&replication, &ctx, admin_types::ReplDiffOpts { prefix: "dir/".to_string(), ..Default::default() }).await;
    assert_eq!(under_prefix.len(), 1);
    let other_target = sorted_diff(&replication, &ctx, admin_types::ReplDiffOpts { arn: "arn:minio:replication::other:dst".to_string(), ..Default::default() }).await;
    assert!(other_target.iter().all(|info| info.targets.is_empty()), "only the targets asked for are reported");

    replication.server.make_bucket("plain").await;
    assert!(get_replication_diff(replication.server.app, &ctx, objects, "plain", admin_types::ReplDiffOpts::default()).await.is_err(), "a bucket without replication has no difference");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_the_replication_of_an_object_skips_what_cannot_be_replicated() {
    let replication = Replication::start("heal-queue").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let info = replication.server.put_object(SOURCE, "unreplicated", b"payload").await;

    queue_replication_heal(app, &ctx, SOURCE, ObjectInfo { mod_time: Timestamp::default(), ..info.clone() }, 0).await;
    queue_replication_heal(app, &ctx, "no-such-bucket", info.clone(), 0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(replication.remote.latest("unreplicated").is_none(), "nothing was queued for those");

    queue_replication_heal(app, &ctx, SOURCE, info, 0).await;
    eventually("the object on the remote", || replication.remote.latest("unreplicated").is_some()).await;
    replication.wait_for_status("unreplicated", "COMPLETED").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_replication_of_a_bucket_without_a_target_is_not_wanted_for_any_object() {
    let server = TestServer::start("repl-no-target").await;
    server.make_bucket("plain").await;
    let options = MustReplicateOptions { op_type: s3lite_services::internal::bucket::replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    let decision = must_replicate(server.app, &Ctx::background(), "plain", "object", options).await;
    assert!(!decision.replicate_any());
}

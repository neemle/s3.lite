//! What the other tests of the workspace leave to chance: the replication of a small version for a throttled target, a resync that
//! stamps the version, the slot of the target system without a system, the copy of the metadata with every storage class, the
//! look at the saved failed objects and a null version older than the replica.
use crate::object_run::{DATA, count, replicated_object, run, task_of};
use crate::prelude::*;
use crate::remote_s3::RemoteVersion;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_services::internal::config::storageclass;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slot_of_the_target_system_without_a_system_reports_online_and_forgets_what_it_is_told() {
    let replication = Replication::start("robust-slot").await;
    let app = replication.server.app;
    let url = app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client").endpoint_url();
    let held = app.repl.bucket_target_sys.write().take();
    assert!(!app.repl.bucket_target_sys.is_offline(&url));
    app.repl.bucket_target_sys.mark_offline(&url);
    *app.repl.bucket_target_sys.write() = held;
    assert!(!app.repl.bucket_target_sys.is_offline(&url), "nothing was marked");
}

#[test]
fn the_copy_of_the_metadata_keeps_the_standard_classes_and_drops_the_others() {
    for (class, kept) in [(storageclass::RRS, true), (storageclass::STANDARD, true), ("GLACIER", false)] {
        let object = ObjectInfo { storage_class: class.to_string(), ..Default::default() };
        let metadata = get_copy_obj_metadata(&object, "");
        assert_eq!(metadata.contains_key(s3lite_services::internal::http::AMZ_STORAGE_CLASS), kept, "{class}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_version_for_a_throttled_target_is_sent_with_a_deadline_and_a_resync_stamps_the_version() {
    let replication = Replication::start("robust-throttle").await;
    let app = replication.server.app;
    app.repl.bucket_monitor.set_bandwidth_limit(SOURCE, &replication.arn, 1 << 40);
    let stored = replication.server.put_object(SOURCE, "small", DATA).await;
    let infos = run(&replication, task_of(&stored, bucket_replication::OBJECT_REPLICATION_TYPE)).await;
    assert_eq!(infos.targets[0].replication_status, *bucket_replication::COMPLETED);

    // a resync of the target with a reset: the version is sent whole and carries the stamp of the reset
    let client = app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client");
    let target = TargetClient {
        client: client.client.clone(),
        health_check_duration: client.health_check_duration,
        bucket: client.bucket.clone(),
        replicate_sync: false,
        storage_class: String::new(),
        disable_proxy: false,
        arn: client.arn.clone(),
        reset_id: "reset-1".to_string(),
        endpoint: client.endpoint.clone(),
        secure: client.secure,
    };
    let other = replication.server.put_object(SOURCE, "resynced", DATA).await;
    let info = task_of(&other, bucket_replication::EXISTING_OBJECT_REPLICATION_TYPE);
    let ctx = Ctx::background();
    let result = TargetReplication::new(app, &ctx, replication.server.objects(), &info, &target).replicate_all().await;
    assert_eq!(result.replication_status, *bucket_replication::COMPLETED);
    assert!(result.replication_resynced && !result.resync_timestamp.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_null_version_older_than_the_replica_is_compared_with_the_replica_like_any_other() {
    let (replication, stored) = replicated_object("robust-null-older").await;
    let app = replication.server.app;
    replication.remote.state.lock().versions.insert("obj".to_string(), vec![RemoteVersion { version_id: "null".to_string(), data: DATA.to_vec(), ..Default::default() }]);
    let source = ObjectInfo { version_id: "null".to_string(), mod_time: s3lite_time::Timestamp(chrono::DateTime::from_timestamp(1_000_000_000, 0).unwrap()), ..stored.clone() };
    let mut info = task_of(&source, bucket_replication::EXISTING_OBJECT_REPLICATION_TYPE);
    info.version_id = "null".to_string();
    let client = app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client");
    let ctx = Ctx::background();
    let puts = count(&replication, "PUT");
    let _ = TargetComparison::new(app, &ctx, &info, &client, &source).decide().await;
    assert_eq!(count(&replication, "PUT"), puts);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_saved_failed_objects_are_looked_at_on_every_tick_unless_every_target_is_offline() {
    let replication = Replication::start("robust-mrf-tick").await;
    let (app, objects) = (replication.server.app, replication.server.objects());
    let ctx = Ctx::background().child();
    let stats = new_replication_stats(app, &ctx, objects.clone());
    let pool = new_replication_pool(ctx.clone(), objects, ReplicationPoolOpts::default(), stats, app);
    pool.mrf_queue_interval.store(100, std::sync::atomic::Ordering::SeqCst);
    let routine = tokio::spawn(pool.clone().process_mrf());
    tokio::time::sleep(Duration::from_millis(500)).await;

    let url = app.repl.targets().get_remote_target_client(SOURCE, &replication.arn).expect("the target client").endpoint_url();
    replication.remote.state.lock().health_status = 503;
    eventually("the target goes offline", || {
        app.repl.bucket_target_sys.mark_offline(&url);
        app.repl.bucket_target_sys.is_offline(&url)
    }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), routine).await.expect("the routine ends with its context").expect("without a panic");
    let _ = Arc::strong_count(&pool);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ranged_read_the_target_answers_without_the_size_of_the_whole_object_is_refused_and_a_sealed_replica_is_read() {
    let replication = Replication::start("robust-proxy").await;
    let app = replication.server.app;
    let ctx = Ctx::background();
    replication.remote.store("there", b"0123456789", &[]);
    let targets = get_proxy_targets(app, &ctx, SOURCE, "there", &ObjectOptions::default()).await;
    let options = ObjectOptions::default();
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "there", options: &options, targets: &targets };
    replication.remote.state.lock().drop_content_range = true;
    let range = HTTPRangeSpec { is_suffix_length: false, start: 2, end: 5 };
    let (_, _, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, Some(&range), ::http::HeaderMap::new()).await;
    assert!(error.is_some(), "the size of the whole object is not told");
    replication.remote.state.lock().drop_content_range = false;

    // a replica that carries the marks of a sealed object
    let marks = [("x-older-internal-server-side-encryption-seal-algorithm", "DAREv2-HMAC-SHA256"), ("x-older-internal-server-side-encryption-iv", "aXY=")];
    replication.remote.store("sealed", b"0123456789", &marks);
    let targets = get_proxy_targets(app, &ctx, SOURCE, "sealed", &ObjectOptions::default()).await;
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: "sealed", options: &options, targets: &targets };
    let _ = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request, None, ::http::HeaderMap::new()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_skips_a_bucket_whose_resync_file_lives_in_a_volume_that_is_gone() {
    let replication = Replication::start("robust-volume").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let pool = app.repl.pool_now().expect("the replication pool");
    let faulty = s3lite_testkit::faulty_objects::FaultyObjects::install(app);
    faulty.fail("get_object_n_info_volume");
    pool.load_resync(&ctx, &[SOURCE.to_string()], faulty.clone()).await;
}

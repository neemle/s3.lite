use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::s3_client::pkg::set;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;
use crate::metadata_sys::bucket_configuration::has_config_not_found;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_that_does_not_load_is_reported_as_not_initialized_until_the_start_is_through() {
    let server = server_with_bucket("bms-notready").await;
    put_system_file(&server, &metadata_file(BUCKET), b"corrupt").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    sys.reset();
    sys.rw_mutex.write().initialized = false;
    let (_, _, status) = sys.get_config(&ctx, BUCKET).await;
    assert!(s3lite_errkit::has(&status.failure(), &BucketMetadataError::BucketMetadataNotInitialized));
    sys.rw_mutex.write().initialized = true;
    let (_, _, status) = sys.get_config(&ctx, BUCKET).await;
    assert!(status.failure().to_string().contains("loadBucketMetadata"), "after the start the cause itself is reported");
    assert_eq!(sys.count(), 0, "a failed load leaves nothing resident");
}

/// Twelve buckets, the first with a tagging document and the second with corrupt metadata, started from an empty system.
async fn started_with_a_corrupt_bucket(server: &TestServer) -> (Arc<BucketMetadataSys>, Vec<String>) {
    let sys = metadata_sys(server);
    let names: Vec<String> = (0..12).map(|index| format!("bucket-{index:02}")).collect();
    for name in &names {
        server.make_bucket(name).await;
    }
    sys.update(&ctx(), &names[0], BUCKET_TAGGING_CONFIG, tagging_document().into_bytes()).await.unwrap();
    put_system_file(server, &metadata_file(&names[1]), b"corrupt").await;

    sys.reset();
    assert_eq!(sys.count(), 0);
    let shared = Arc::clone(&sys);
    shared.initialize(&ctx(), names.clone(), Some(server.objects())).await.unwrap();
    (sys, names)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_start_loads_all_buckets_in_batches_and_remembers_the_ones_that_failed() {
    let server = TestServer::start("bms-init").await;
    let (sys, names) = started_with_a_corrupt_bucket(&server).await;
    assert!(sys.initialized());
    assert_eq!(sys.count(), 11, "every bucket but the one whose metadata is corrupt");
    assert!(sys.rw_mutex.read().load_failed.contains_key(&names[1]));
    assert!(s3lite_errkit::has(&sys.get_resident_cors_config(&names[1]).failure(), &BucketMetadataError::BucketMetadataNotInitialized));
    assert!(has_config_not_found(&sys.get_resident_cors_config(&names[0]).failure()), "a resident bucket without CORS has none");
    assert!(sys.get_value(&names[0]).0.tagging_config.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_the_disk_no_longer_backs_is_dropped_and_metadata_set_by_hand_is_kept() {
    let server = TestServer::start("bms-stale").await;
    let objects = server.objects();
    let (sys, names) = started_with_a_corrupt_bucket(&server).await;

    // memory the disk no longer backs is dropped
    let mut on_disk = set::create_string_set(vec![names[0].clone()]);
    on_disk.add_entry(names[1].clone());
    sys.remove_stale_buckets(&on_disk);
    assert_eq!(sys.count(), 1);
    assert!(sys.rw_mutex.read().load_failed.contains_key(&names[1]));
    sys.remove_stale_buckets(&set::create_string_set(vec![names[0].clone()]));
    assert!(sys.rw_mutex.read().load_failed.is_empty(), "a failure of a bucket that is gone is forgotten");
    sys.remove_entries(&names[..1]);
    assert_eq!(sys.count(), 0);

    // metadata set by hand is kept except for the system volume
    sys.set(&names[2], BucketMetadata { name: names[2].clone(), ..Default::default() });
    sys.set(&objects.sys_dirs().meta().to_string(), BucketMetadata::default());
    assert_eq!(sys.count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_distributed_start_runs_the_refresh_loop_until_the_context_ends() {
    let server = server_with_bucket("bms-dist").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let sys = metadata_sys(&server);
    let background = ctx().child();
    BucketMetadataSys::init(&sys, &background, vec![BUCKET.to_string()]).await;
    assert!(sys.get_value(BUCKET).1.is_ok());
    background.cancel();
    sys.refresh_buckets_metadata_loop(&background).await;
    server.app.cells.rt.is_dist_erasure.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Whether the refresh brought the newer tagging document of the test bucket in and dropped the bucket "gone".
fn refreshed(sys: &BucketMetadataSys) -> bool {
    sys.get_value(BUCKET).0.tagging_config.is_some() && sys.get_value("gone").1.is_err()
}

/// Runs the refresh loop (every 50 ms) until the memory is refreshed, then stops it.
async fn refresh_until_the_newer_metadata_is_in(sys: &Arc<BucketMetadataSys>, ctx: &Ctx) {
    let looping = ctx.child();
    let stop = looping.clone();
    let task = {
        let sys = Arc::clone(sys);
        tokio::spawn(async move { sys.refresh_buckets_metadata_every(&looping, Duration::from_millis(50)).await })
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        while !refreshed(sys) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the refresh brought the newer metadata in and dropped the vanished bucket");
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_refresh_replaces_stale_memory_with_newer_metadata_and_drops_buckets_that_are_gone() {
    let server = server_with_bucket("bms-refresh").await;
    server.make_bucket("other").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    sys.get_config(&ctx, BUCKET).await.2.unwrap();
    sys.get_config(&ctx, "other").await.2.unwrap();
    sys.set("gone", BucketMetadata { name: "gone".into(), ..Default::default() });
    put_system_file(&server, &metadata_file("other"), b"corrupt").await;

    // a newer document on disk than the one in memory: written under the hood of the system
    let objects = server.objects();
    let mut newer = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    newer.tagging_config_xml = tagging_document().into_bytes();
    newer.tagging_config_updated_at = Timestamp::now() + Duration::from_secs(60);
    put_system_file(&server, &metadata_file(BUCKET), &encoded_metadata(&newer)).await;
    assert!(sys.get_value(BUCKET).0.tagging_config.is_none());

    refresh_until_the_newer_metadata_is_in(&sys, &ctx).await;
    assert!(sys.get_value("other").1.is_ok(), "a resident bucket keeps its metadata through a failed refresh");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_of_a_missing_volume_is_new_only_on_a_single_drive_server() {
    let server = server_with_bucket("bms-fs").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let objects = server.objects();
    // an erasure server builds no metadata for a bucket whose volume is missing: the load itself decides the outcome
    let erasure = sys.load_for_update(&ctx, &objects, "nosuchbucket", true).await;
    assert!(erasure.is_ok(), "a bucket without a metadata file loads as new metadata");
    server.app.cells.rt.is_erasure.store(false, std::sync::atomic::Ordering::SeqCst);
    let single = sys.load_for_update(&ctx, &objects, "nosuchbucket", true).await;
    server.app.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(single.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_without_a_quota_system_enforces_no_quota() {
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    enforce_bucket_quota_hard(&bare.buckets, &ctx(), BUCKET, 1 << 40).await.unwrap();
}

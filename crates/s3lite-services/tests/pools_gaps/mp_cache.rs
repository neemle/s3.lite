//! The cache of the uploads a node started drops the uploads that are older than the expiry when its timer fires.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectOptions};
use s3lite_services::cmd::ErasureServerPools;
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_that_outlived_the_expiry_leaves_the_cache_when_the_cleanup_timer_fires() {
    let server = TestServer::start_with_config("pg3-mp-cache", &["api stale_uploads_cleanup_interval=1s stale_uploads_expiry=1s".to_string()]).await;
    server.make_bucket_with("mpcache", MakeBucketOptions::default()).await;
    let objects = server.objects();
    let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools");
    let ctx = Ctx::background();
    let started = objects.new_multipart_upload(&ctx, "mpcache", "o", ObjectOptions::default()).await.expect("an upload");
    assert!(pools.mp_cache.contains_key(&started.upload_id), "the node remembers the upload it started");

    let cleanup_ctx = ctx.child();
    let cleaning = {
        let (layer, cleanup_ctx) = (objects.clone(), cleanup_ctx.clone());
        tokio::spawn(async move { layer.as_any().downcast_ref::<ErasureServerPools>().expect("pools").cleanup_stale_mp_cache(&cleanup_ctx).await })
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        while pools.mp_cache.contains_key(&started.upload_id) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the upload is dropped after its expiry");
    cleanup_ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), cleaning).await.expect("the cleanup ends with its context").expect("no panic");
}

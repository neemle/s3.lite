//! Decommissioning a pool: its objects move to the other pools, the pool takes no new writes, the state survives a cancel.
use super::fixture::TestServer;
use crate::cmd::*;
use s3lite_ctx::Ctx;
use std::path::Path;
use std::time::Duration;

fn holds(server: &TestServer, pool: usize, bucket: &str, object: &str) -> bool {
    Path::new(server.drive(pool, 0, 0)).join(bucket).join(object).join("xl.meta").exists()
}

async fn wait_until_ended(server: &TestServer, pool: i32) -> PoolStatus {
    let ctx = Ctx::background();
    let pools = server.pools();
    for _ in 0..600 {
        let status = pools.status(&ctx, pool).await.unwrap();
        if status.decommission.as_ref().is_some_and(|decommission| decommission.complete || decommission.failed) {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the decommission of pool {pool} did not end in a minute");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decommission_needs_a_pool_to_move_to_and_a_pool_to_decommission() {
    let single = TestServer::start("decommission-single").await;
    let ctx = Ctx::background();
    let pools = single.pools();
    assert!(s3lite_errkit::has(&pools.decommission(&ctx, &[0]).await.unwrap_err(), &RequestError::InvalidArgument), "the only pool cannot be decommissioned");
    assert!(pools.start_decommission(&ctx, &[0]).await.is_err());
    assert!(pools.decommission_cancel(&ctx, 0).await.is_err());
    assert!(!pools.is_decommission_running());

    let server = TestServer::start_pools("decommission-args", 2).await;
    let pools = server.pools();
    assert!(s3lite_errkit::has(&pools.decommission(&ctx, &[]).await.unwrap_err(), &RequestError::InvalidArgument));
    assert!(pools.start_decommission(&ctx, &[]).await.is_err());
    assert!(pools.status(&ctx, -1).await.is_err());
    assert!(pools.status(&ctx, 7).await.is_err());
    assert!(pools.decommission_cancel(&ctx, -1).await.is_err());
    assert!(s3lite_errkit::has(&pools.decommission_cancel(&ctx, 0).await.unwrap_err(), &PoolOpError::DecommissionNotStarted), "nothing runs to cancel");
    let idle = pools.status(&ctx, 1).await.unwrap();
    assert_eq!(idle.id, 1);
    let space = idle.decommission.unwrap();
    assert!(space.total_size > 0 && !space.complete && !space.failed && !space.canceled);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_objects_of_a_decommissioned_pool_move_to_the_other_pool_and_new_writes_avoid_it() {
    let server = TestServer::start_pools("decommission-move", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "plain", MakeBucketOptions::default()).await.unwrap();
    server.objects().make_bucket(&ctx, "versioned", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let mut expected: Vec<(String, String, Vec<u8>)> = Vec::new();
    for index in 0..14 {
        let size = if index % 5 == 0 { 2 * 1024 * 1024 + index } else { 100 + index };
        let data: Vec<u8> = (0..size).map(|offset| (offset * 7 + index) as u8).collect();
        let name = format!("plain-{index:02}");
        server.put_object("plain", &name, &data).await;
        expected.push(("plain".to_string(), name, data));
    }
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    let mut history = Vec::new();
    for round in 0..3 {
        for key in ["a", "b", "c"] {
            let stored = server.put_object_with("versioned", key, format!("{key} {round}").as_bytes(), versioned()).await;
            history.push((key, round, stored.version_id));
        }
    }
    let marker = server.delete_object("versioned", "b", versioned()).await.unwrap();
    assert!(marker.delete_marker);

    let pools = server.pools();
    pools.decommission(&ctx, &[0]).await.unwrap();
    assert!(s3lite_errkit::has(&pools.decommission(&ctx, &[0]).await.unwrap_err(), &PoolOpError::DecommissionAlreadyRunning) || pools.status(&ctx, 0).await.unwrap().decommission.unwrap().complete, "a second start is refused while the first runs");
    let status = wait_until_ended(&server, 0).await;
    let decommission = status.decommission.unwrap();
    assert!(decommission.complete && !decommission.failed, "{decommission:?}");
    assert_eq!(decommission.items_decommission_failed, 0);
    assert!(!pools.is_decommission_running());

    for (bucket, name, data) in &expected {
        assert!(!holds(&server, 0, bucket, name), "{name} left pool 0");
        assert_eq!(&server.read_object(bucket, name).await.unwrap(), data, "{name}");
    }
    for (key, round, version_id) in &history {
        let options = ObjectOptions { version_id: version_id.clone(), versioned: true, ..Default::default() };
        assert_eq!(server.read_object_with("versioned", key, None, options).await.unwrap(), format!("{key} {round}").as_bytes());
        assert!(!holds(&server, 0, "versioned", key));
    }
    assert!(server.read_object("versioned", "b").await.is_err(), "the delete marker moved with the object");
    assert!(server.read_object("versioned", "a").await.is_ok());

    for index in 0..10 {
        let name = format!("after-{index}");
        server.put_object("plain", &name, name.as_bytes()).await;
        assert!(!holds(&server, 0, "plain", &name) && holds(&server, 1, "plain", &name), "{name} is written to the pool that stays");
    }
    let listed = server.objects().list_objects(&ctx, ListObjectsArgs { bucket: "plain", prefix: "", marker: "", delimiter: "", max_keys: 1000 }).await.unwrap();
    assert_eq!(listed.objects.len(), expected.len() + 10);

    // the state is read back by a node that starts afterwards
    pools.reload_pool_meta(&ctx).await.unwrap();
    assert!(pools.status(&ctx, 0).await.unwrap().decommission.unwrap().complete);
    assert!(pools.decommission_cancel(&ctx, 0).await.is_ok(), "a decommission that ended can still be canceled");
    assert!(pools.status(&ctx, 0).await.unwrap().decommission.unwrap().canceled);
}

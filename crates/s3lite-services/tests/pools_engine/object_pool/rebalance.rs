//! Rebalancing a pool: its objects move to the other pools until the free space goal is reached, and a stop ends it.
use super::fixture::TestServer;
use s3lite_pool_admin::pool_rebalance::{ErasureServerPoolsPoolRebalance1, REBAL_SAVE_STATS, REBAL_SAVE_STOPPED_AT};
use s3lite_pools::HealingTrackerPersist;
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_pools::erasure_server_pool_rebalance::{REBAL_COMPLETED, REBAL_STARTED, RebalanceInfo, RebalanceMeta};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketMetadataRegistry, BucketMetadataStore, ObjectIO, PoolOpError, pools};
use s3lite_service_core::cmd::hub_ports::{
    PoolDecommissionControl, PoolRebalanceControl, PoolRebalanceRunner, PoolTopologyBroadcast,
    TierConfigEditing,
};
use s3lite_service_core::cmd::pools_types::RebalStatus;
use s3lite_types::cmd::FileInfo;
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
use s3lite_ctx::Ctx;
use std::path::Path;
use std::time::Duration;

fn holds(server: &TestServer, pool: usize, bucket: &str, object: &str) -> bool {
    Path::new(server.drive(pool, 0, 0)).join(bucket).join(object).join("xl.meta").exists()
}

// Two pools with 24 objects, and the rebalance metadata of a pool 0 that has to give up a lot of data.
async fn prepared(tag: &str, goal: f64) -> (TestServer, Vec<String>) {
    let server = TestServer::start_pools(tag, 2).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    let names: Vec<String> = (0..24).map(|index| format!("object-{index:02}")).collect();
    for (index, name) in names.iter().enumerate() {
        let data: Vec<u8> = (0..(300 + index * 1000)).map(|offset| (offset + index) as u8).collect();
        server.put_object("bucket", name, &data).await;
    }
    let pools = server.pools();
    pools.init_rebalance_meta(&ctx, &["bucket".to_string()]).await.unwrap();
    let mut meta = pools.rebal_meta.read().clone().unwrap();
    meta.percent_free_goal = goal;
    let stats = meta.pool_stats[0].as_mut().unwrap();
    stats.participating = true;
    stats.info.status = REBAL_STARTED;
    stats.init_free_space = 0;
    stats.init_capacity = 1 << 40;
    // Whether pool 1 takes part is computed at the start from the real free space of the drives, which differs from run to run: it does not take part here.
    let other = meta.pool_stats[1].as_mut().unwrap();
    other.participating = false;
    other.info = RebalanceInfo::default();
    meta.save(&ctx, pools.server_pools[0].as_ref()).await.unwrap();
    *pools.rebal_meta.write() = Some(meta);
    (server, names)
}

fn status_of(pools: &ErasureServerPools, pool: usize) -> RebalStatus {
    pools.rebal_meta.read().as_ref().unwrap().pool_stats[pool].as_ref().unwrap().info.status
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_moves_the_objects_of_a_pool_that_is_too_full_to_the_other_pool() {
    let (server, names) = prepared("rebalance-move", 0.9).await;
    let ctx = Ctx::background();
    let pools = server.pools();
    assert!(pools.is_rebalance_started(&ctx).await);
    assert!(pools.is_pool_rebalancing(0) && !pools.is_pool_rebalancing(1));
    pools.start_rebalance();

    for _ in 0..600 {
        if status_of(&pools, 0) != REBAL_STARTED {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status_of(&pools, 0), REBAL_COMPLETED);
    for (index, name) in names.iter().enumerate() {
        assert!(!holds(&server, 0, "bucket", name), "{name} left pool 0");
        let data: Vec<u8> = (0..(300 + index * 1000)).map(|offset| (offset + index) as u8).collect();
        assert_eq!(server.read_object("bucket", name).await.unwrap(), data, "{name}");
    }
    let stats = pools.rebal_meta.read().as_ref().unwrap().pool_stats[0].clone().unwrap();
    assert!(stats.num_objects > 0 && stats.bytes > 0 && stats.rebalanced_buckets == vec!["bucket".to_string()] && stats.buckets.is_empty(), "{stats:?}");
    assert!(!pools.is_rebalance_started(&ctx).await, "a completed rebalance is not running");
    assert!(!pools.is_pool_rebalancing(0));

    // the metadata that was saved on the drives tells the same
    let mut saved = RebalanceMeta::default();
    saved.load(&ctx, pools.server_pools[0].as_ref()).await.unwrap();
    assert_eq!(saved.pool_stats[0].as_ref().unwrap().info.status, REBAL_COMPLETED);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_within_five_percent_of_the_free_space_goal_has_nothing_to_move() {
    let (server, names) = prepared("rebalance-goal", 0.9).await;
    let pools = server.pools();
    let before = names.iter().filter(|name| holds(&server, 0, "bucket", name)).count();
    {
        let mut guard = pools.rebal_meta.write();
        let meta = guard.as_mut().unwrap();
        meta.pool_stats[0].as_mut().unwrap().init_free_space = (meta.percent_free_goal * (1u64 << 40) as f64) as u64;
    }
    assert!(pools.check_if_rebalance_done(0));
    assert_eq!(status_of(&pools, 0), REBAL_COMPLETED);
    assert!(pools.check_if_rebalance_done(0), "a completed pool stays done");
    pools.start_rebalance();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let held = names.iter().filter(|name| holds(&server, 0, "bucket", name)).count();
    assert_eq!(held, before, "nothing moves for a completed pool");
    let (bucket, found) = pools.next_rebal_bucket(0);
    assert!(!found && bucket.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_rebalance_keeps_the_objects_it_has_not_moved() {
    let (server, names) = prepared("rebalance-stop", 0.9).await;
    let ctx = Ctx::background();
    let pools = server.pools();
    pools.stop_rebalance().unwrap();
    pools.start_rebalance();
    pools.stop_rebalance().unwrap();
    pools.save_rebalance_stats(&ctx, 0, REBAL_SAVE_STOPPED_AT).await.unwrap();
    assert!(!pools.is_pool_rebalancing(0), "a stopped rebalance does not hold its pool");
    assert!(!pools.is_rebalance_started(&ctx).await);
    pools.start_rebalance();
    for name in &names {
        assert!(server.read_object("bucket", name).await.is_ok(), "{name} is still readable");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rebalance_state_of_a_server_without_a_rebalance_is_empty() {
    let server = TestServer::start_pools("rebalance-none", 2).await;
    let ctx = Ctx::background();
    let pools = server.pools();
    assert!(!pools.is_rebalance_started(&ctx).await);
    assert!(!pools.is_pool_rebalancing(0));
    pools.start_rebalance();
    pools.stop_rebalance().unwrap();
    assert_eq!(pools.next_rebal_bucket(0), (String::new(), false));
    pools.update_pool_stats(0, "bucket", &FileInfo::default());
    pools.bucket_rebalance_done("bucket", 0);
    assert_eq!(pools.find_index(5), 0);
    let error = pools.save_rebalance_stats(&ctx, 0, REBAL_SAVE_STATS).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &PoolOpError::RebalanceNotStarted), "{error}");
    assert!(pools.load_rebalance_meta(&ctx).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_pool_gets_statistics_when_the_rebalance_metadata_is_loaded() {
    let (server, _) = prepared("rebalance-expand", 0.5).await;
    let ctx = Ctx::background();
    let pools = server.pools();
    pools.rebal_meta.write().as_mut().unwrap().pool_stats.pop();
    assert_eq!(pools.find_index(1), -1);
    pools.update_rebalance_stats(&ctx).await.unwrap();
    assert_eq!(pools.find_index(1), 1);
    assert_eq!(pools.find_index(-1), -1);
    pools.update_pool_stats(1, "bucket", &FileInfo { name: "key".to_string(), size: 10, is_latest: true, ..Default::default() });
    pools.bucket_rebalance_done("unknown", 1);
    assert_eq!(pools.next_rebal_bucket(1), (String::new(), false), "a pool that does not participate has no bucket to rebalance");
    assert_eq!(pools.next_rebal_bucket(0).0, "bucket");
}

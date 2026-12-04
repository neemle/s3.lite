//! The narrow ports the core sees of the pool layer: every answer of a port is the answer of the node behind it, and
//! every ask of a port reaches the administration or the drives the node was built from.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_decommission_port_asks_the_administration_of_the_node_and_answers_with_it() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();

    let refused = PoolDecommissionControl::decommission(&*pools, &ctx, &[0, 1]).await.unwrap_err();
    assert_eq!(engine.decommission_calls(), vec![0, 1], "the port asks the administration of the node for the pools it was given; it does not empty a pool itself");
    assert!(refused.to_string().contains("[0, 1]"), "the port answers with what the administration said: {refused}");

    engine.answer_decommission(vec![Ok(())]);
    PoolDecommissionControl::decommission(&*pools, &ctx, &[1]).await.expect("the administration accepted the decommission of the second pool");
    assert_eq!(engine.decommission_calls(), vec![0, 1, 1], "a second ask reaches the administration again");

    assert!(!PoolDecommissionControl::is_decommission_running(&*pools), "no decommission of the administration of a test is running");
    assert!(PoolDecommissionControl::decommission_cancel(&*pools, &ctx, 2).await.unwrap_err().to_string().contains("pool 2"), "the pool to cancel is the one the port was given");
    assert!(PoolDecommissionControl::status(&*pools, &ctx, 3).await.unwrap_err().to_string().contains("pool 3"), "the pool to report is the one the port was given");
    assert!(PoolDecommissionControl::reload_pool_meta(&*pools, &ctx).await.unwrap_err().to_string().contains("pool metadata"), "the reload of the pool metadata belongs to the administration");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rebalance_port_starts_a_rebalance_on_the_node_and_reads_it_back_from_the_drives() {
    let (pools, _drives, engine) = configured_writable_pools_with_engine(2, 4, |_, _, _| {});
    let ctx = Ctx::background();

    assert!(pools.rebal_meta.read().is_none(), "a node that never started a rebalance holds no rebalance metadata");
    PoolRebalanceControl::load_rebalance_meta(&*pools, &ctx).await.expect("a node with no rebalance on its drives starts without one");
    assert!(pools.rebal_meta.read().is_none(), "loading nothing leaves the node without a rebalance");

    let id = PoolRebalanceControl::init_rebalance_meta(&*pools, &ctx, &[WRITABLE_BUCKET.to_string()]).await.expect("the node starts a rebalance of its bucket");
    assert!(!id.is_empty(), "the rebalance the node started carries an id");
    let started = pools.rebal_meta.read().clone().expect("the node remembers the rebalance it started");
    assert_eq!(started.id, id, "the rebalance of the node is the one the port returned");
    assert_eq!(started.pool_stats.len(), 2, "the rebalance keeps the space of every pool of the node");
    assert!(started.pool_stats.iter().all(|stats| stats.is_some()), "every pool of the node was measured for it");

    *pools.rebal_meta.write() = None;
    PoolRebalanceControl::load_rebalance_meta(&*pools, &ctx).await.expect("a node that restarts reads the rebalance its drives hold");
    let reloaded = pools.rebal_meta.read().clone().expect("the rebalance of the first pool was read back");
    assert_eq!(reloaded.id, id, "the rebalance is read back from the drives of the first pool, not from the memory of the node");

    assert!(!PoolRebalanceControl::is_rebalance_started(&*pools, &ctx).await, "the runner of the administration of a test never started");
    assert!(PoolRebalanceControl::stop_rebalance(&*pools).unwrap_err().to_string().contains("rebalance"), "stopping the rebalance belongs to the administration");
    assert!(PoolRebalanceControl::save_rebalance_stats(&*pools, &ctx, 1, RebalSaveOpts::default()).await.unwrap_err().to_string().contains("pool 1"), "the pool whose stats are saved is the one the port was given");

    PoolRebalanceRunner::start_rebalance(&*pools);
    assert_eq!(engine.restart_calls(), Vec::<usize>::new(), "starting the runner of the administration of a test starts no routine");
    assert_eq!(pools.rebal_meta.read().as_ref().expect("the rebalance of the node is still the one it started").id, id, "starting the runner changes nothing of the rebalance itself");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_inventory_port_answers_what_the_node_holds() {
    let (pools, drives) = formatted_writable_pools(2, 4);
    let ctx = Ctx::background();

    assert_eq!(PoolInventory::pool_count(&*pools), 2, "the node was started with two pools");
    assert!(!PoolInventory::single_pool(&*pools), "a node of two pools is not a single-pool node");
    let (one_pool, _) = writable_pools(1, 4);
    assert!(PoolInventory::single_pool(&*one_pool) && PoolInventory::pool_count(&*one_pool) == 1, "a node of one pool is");

    let info = PoolInventory::storage_info(&*pools, &ctx, false).await;
    assert_eq!(info.disks.len(), 8, "every drive of every pool of the node is inventoried");
    assert_eq!(info.disks.iter().filter(|disk| disk.pool_index == 1).count(), 4, "the drives of the second pool name the pool they sit in");

    let drive_id = drives[5].get_disk_id().expect("a formatted test drive names itself");
    assert_eq!(PoolInventory::locate_drive(&*pools, &drive_id), Some((1, 0, 1)), "the drive is found at the pool, the set and the disk the format of the node names it at");
    assert_eq!(PoolInventory::locate_drive(&*pools, "a-drive-this-node-does-not-hold"), None, "a drive the format of the node does not name is not located");

    pools.mp_cache.insert("upload-of-a-client".to_string(), MultipartInfo::default());
    PoolInventory::clear_upload_id(&*pools, "upload-of-a-client").expect("the node forgets an upload it was told to forget");
    assert!(!pools.mp_cache.contains_key("upload-of-a-client"), "the open upload of the client is gone from the cache of the node");
    PoolInventory::clear_upload_id(&*pools, "an-upload-never-started").expect("forgetting an upload the node does not hold is not an error");
}
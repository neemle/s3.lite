//! The object layer of a node as it starts: the leader lock it answers with and the pools it remembers from its
//! drives, the retry of an initialization its drives refused once, the fatal end of one they cannot answer for at
//! all, the cache of open uploads it keeps clean while it runs, and the space each of its pools offers for a write.

use crate::erasure_server_pool::pool_drive_tests::{TestDrive, DISK_TOTAL, DISK_USED};
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool_decom::{POOL_META_NAME, POOL_META_VERSION_V1, PoolMeta};
use crate::internal::logger;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

/// The name a write is sized for, in the bucket the fixture seeds.
const FIRST_NAME: &str = "one.jpg";
/// The size of a write every healthy drive of the fixture has room for.
const SMALL_WRITE: i64 = 1024;
/// The size of a write no drive of the fixture can hold: half of it does not fit on one disk.
const HUGE_WRITE: i64 = 1 << 50;
/// The command line of a pool this node does not have, named by the record of an earlier boot.
const GONE_POOL: &str = "/data/pool-9/disk-{0...3}";

/// The command line the fixture gives the pool at `index` of a node with four drives per pool.
fn pool_cmd_line(index: usize) -> String {
    format!("/data/pool-{index}/disk-{{0...3}}")
}

/// The free space one healthy drive of the fixture answers with.
fn free_of_one_drive() -> u64 {
    DISK_TOTAL - DISK_USED
}

/// An open upload of the node, initiated at a given time.
fn upload(bucket: &str, object: &str, upload_id: &str, initiated: Timestamp) -> MultipartInfo {
    MultipartInfo {
        bucket: bucket.to_string(),
        object: object.to_string(),
        upload_id: upload_id.to_string(),
        initiated,
        ..Default::default()
    }
}

/// The drives of a node whose every drive answers no capacity at all.
fn drive_without_capacity(_pool: usize, _disk: usize, drive: &mut TestDrive) {
    drive.total_space = 0;
    drive.free_space = 0;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_node_started_on_its_drives_answers_a_leader_lock_and_remembers_the_pools_it_opened() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();

    let leader_lock = pools.clone().start(&ctx, &pools.deps).await;
    assert!(
        Arc::ptr_eq(&leader_lock.timeout, &pools.deps.shared_lock_timeout),
        "the leader lock of the started node waits with the timeout of the node itself"
    );

    let remembered = pools.pool_meta.read().clone();
    assert_eq!(
        remembered.pools.iter().map(|pool| pool.cmd_line.as_str()).collect::<Vec<_>>(),
        [pool_cmd_line(0).as_str(), pool_cmd_line(1).as_str()],
        "the start of the node loads the pools it has from its drives, it does only know them from the command line"
    );
    assert!(!remembered.dont_save, "a node that has loaded its pool record may save it from now on");

    ctx.cancel();
}

#[tokio::test(start_paused = true)]
async fn the_initialization_of_a_node_whose_drives_refuse_the_pool_record_once_is_tried_again() {
    let (pools, drives) = configured_writable_pools(2, 4, |_, _, drive| {
        drive.raw_read_refusals.lock().push_back((POOL_META_NAME.to_string(), StorageError::DiskNotFound));
    });
    let ctx = Ctx::background();

    pools.initialize_with_retries(&ctx).await;

    let remembered = pools.pool_meta.read().clone();
    assert_eq!(remembered.pools.len(), 2, "the node is initialized after the second try, although its drives refused the first one");
    assert!(!remembered.dont_save, "the record the node read on the second try is adopted, so it may be saved");

    let reads = drives[0].raw_reads.lock();
    let asked = reads.iter().filter(|path| *path == POOL_META_NAME).count();
    assert!(asked >= 2, "the pool record of the drives was asked for again after the refusal, the drives were asked {asked} times: {reads:?}");
}

#[tokio::test(start_paused = true)]
async fn a_pool_record_that_names_a_pool_the_node_does_not_have_ends_the_node_instead_of_being_retried() {
    let (pools, _drives) = configured_writable_pools(2, 4, |_, _, _| {});
    let ctx = Ctx::background();

    // The record of a node whose command line lost a pool while its decommission was still running: nothing the
    // node can retry here, the record itself names something this node cannot have.
    let remembered = PoolMeta {
        version: POOL_META_VERSION_V1,
        pools: [pool_cmd_line(0), GONE_POOL.to_string()].iter().enumerate().map(|(index, cmd_line)| PoolStatus {
            cmd_line: cmd_line.clone(),
            id: index as i32,
            decommission: (index == 1).then(|| PoolDecommissionInfo::default()),
            ..Default::default()
        }).collect(),
        dont_save: false,
    };
    remembered.save(&ctx, &pools.server_pools).await.expect("the record of an earlier boot is on the drives");

    let exited = Arc::new(AtomicI32::new(0));
    let recorder = exited.clone();
    let previous_exit = std::mem::replace(&mut *logger::EXIT_FUNC.write(), Arc::new(move |code: i32| {
        recorder.store(code, Ordering::SeqCst);
        // The node ends here; a unit test answers the end of the process by leaving the retry loop.
        panic!("the node ended instead of retrying");
    }));

    let started = pools.clone();
    let running = tokio::spawn(async move { started.initialize_with_retries(&ctx).await });
    let ended = running.await;
    *logger::EXIT_FUNC.write() = previous_exit;

    assert_eq!(exited.load(Ordering::SeqCst), 1, "a backend failure the node cannot retry is reported as fatal, which ends the process with 1");
    assert!(ended.expect_err("the node that reported a fatal error does not finish its initialization").is_panic(), "the node leaves the retry loop at the first fatal report");
    let adopted = pools.pool_meta.read().clone();
    assert_eq!(adopted.pools.iter().map(|pool| pool.cmd_line.as_str()).collect::<Vec<_>>(),
        [pool_cmd_line(0).as_str(), pool_cmd_line(1).as_str()],
        "the node had already rebuilt the record for the pools it has before the decommission of the pool it has not ended it");
}

#[tokio::test(start_paused = true)]
async fn a_started_node_forgets_the_open_uploads_that_went_stale_without_being_asked_to() {
    let (pools, _drives) = writable_pools(1, 4);
    let interval = pools.deps.api_config.get_stale_uploads_cleanup_interval();
    let expiry = pools.deps.api_config.get_stale_uploads_expiry();
    let ctx = Ctx::background();
    pools.clone().start(&ctx, &pools.deps).await;
    let stale = Timestamp::from_secs_nanos(Timestamp::now().unix() - expiry.as_secs() as i64 - 3600, 0);
    pools.mp_cache.insert("upload-stale".to_string(), upload(WRITABLE_BUCKET, FIRST_NAME, "upload-stale", stale));

    tokio::time::sleep(interval + Duration::from_secs(1)).await;

    assert!(pools.mp_cache.is_empty(), "the start of the node set its cleanup of stale uploads going");

    // The cleanup ends with the node: once its context is cancelled it forgets nothing more, however long the node still lives.
    ctx.cancel();
    pools.mp_cache.insert("upload-after-stop".to_string(), upload(WRITABLE_BUCKET, FIRST_NAME, "upload-after-stop", stale));
    tokio::time::sleep(interval + Duration::from_secs(1)).await;
    assert!(pools.mp_cache.contains_key("upload-after-stop"), "a node whose context is cancelled stops cleaning its cache of open uploads");
}

#[tokio::test(start_paused = true)]
async fn the_cache_of_open_uploads_of_a_node_forgets_the_ones_older_than_the_expiry_of_the_node() {
    let (pools, _drives) = writable_pools(1, 4);
    let interval = pools.deps.api_config.get_stale_uploads_cleanup_interval();
    let expiry = pools.deps.api_config.get_stale_uploads_expiry();

    let ctx = Ctx::background();
    let running = ctx.child();
    let started = pools.clone();
    let cleaning = tokio::spawn(async move { started.cleanup_stale_mp_cache(&running).await });

    let fresh = Timestamp::now();
    let stale = Timestamp::from_secs_nanos(fresh.unix() - expiry.as_secs() as i64 - 3600, 0);
    pools.mp_cache.insert("upload-stale".to_string(), upload(WRITABLE_BUCKET, FIRST_NAME, "upload-stale", stale));
    pools.mp_cache.insert("upload-fresh".to_string(), upload(WRITABLE_BUCKET, "two.jpg", "upload-fresh", fresh));

    tokio::time::sleep(interval + Duration::from_secs(1)).await;
    let mut kept: Vec<String> = pools.mp_cache.iter().map(|entry| entry.key().clone()).collect();
    kept.sort();
    assert_eq!(kept, ["upload-fresh"], "the node forgot the upload older than its expiry of {expiry:?} and kept the one still inside it");

    // The routine runs again on the next interval: an upload that went stale in the meantime is forgotten too.
    pools.mp_cache.insert("upload-late".to_string(), upload(WRITABLE_BUCKET, "three.jpg", "upload-late", stale));
    tokio::time::sleep(interval + Duration::from_secs(1)).await;
    let mut kept: Vec<String> = pools.mp_cache.iter().map(|entry| entry.key().clone()).collect();
    kept.sort();
    assert_eq!(kept, ["upload-fresh"], "the node cleans its cache of open uploads again after every interval of {interval:?}");

    ctx.cancel();
    cleaning.await.expect("the cleanup of the open uploads ends with the context of the node");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_space_a_pool_offers_for_a_write_is_the_free_space_of_the_set_the_name_hashes_to() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();

    let space = pools.get_server_pools_available_space(&ctx, WRITABLE_BUCKET, FIRST_NAME, SMALL_WRITE).await;
    assert_eq!(space.0.iter().map(|pool| pool.index).collect::<Vec<_>>(), [0, 1], "every pool of the node answers for the write");
    for pool in &space.0 {
        assert_eq!(pool.available, free_of_one_drive() * 4 * pools.server_pools[pool.index].set_count as u64,
            "the pool offers the free space of every drive of the set the name hashes to, once per set of the pool");
        assert_eq!(pool.max_used_pct, 0, "the fullest drive of the pool is filled to less than one percent");
    }
    assert_eq!(space.total_available(), free_of_one_drive() * 4 * 2, "both pools together offer their own free space");

    let chosen = pools.get_available_pool_idx(&ctx, WRITABLE_BUCKET, FIRST_NAME, SMALL_WRITE).await;
    assert!((0..2).contains(&chosen), "a write of a node with two pools goes to one of them, it went to {chosen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_whose_drives_cannot_hold_the_write_offers_no_space_for_it() {
    let (pools, _drives) = writable_pools(2, 4);
    let ctx = Ctx::background();

    let space = pools.get_server_pools_available_space(&ctx, WRITABLE_BUCKET, FIRST_NAME, HUGE_WRITE).await;
    assert!(space.0.iter().all(|pool| pool.available == 0),
        "a pool whose drives cannot hold half of the write offers nothing, they answered {:?}",
        space.0.iter().map(|pool| pool.available).collect::<Vec<_>>());
    assert_eq!(pools.get_available_pool_idx(&ctx, WRITABLE_BUCKET, FIRST_NAME, HUGE_WRITE).await, -1,
        "a node with no pool that can hold the write has no pool for it at all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_space_of_a_system_document_is_counted_without_asking_whether_the_drives_can_hold_it() {
    let (pools, _drives) = writable_pools(1, 4);
    let ctx = Ctx::background();

    let space = pools.get_server_pools_available_space(&ctx, pools.sys().meta(), POOL_META_NAME, HUGE_WRITE).await;
    assert_eq!(space.0.len(), 1, "the system bucket of the node sits in every pool of the node");
    assert_eq!(space.0[0].available, free_of_one_drive() * 4,
        "the write of a system document is not refused by the capacity check a name of a user bucket goes through");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_whose_drives_answer_no_capacity_at_all_has_no_pool_for_a_write() {
    let (pools, _drives) = configured_writable_pools(2, 4, drive_without_capacity);
    let ctx = Ctx::background();

    assert_eq!(pools.get_available_pool_idx(&ctx, WRITABLE_BUCKET, FIRST_NAME, SMALL_WRITE).await, -1,
        "a node whose drives answer no capacity has no pool to answer a write with");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_answers_no_capacity_is_left_out_of_the_space_of_its_pool() {
    let (pools, _drives) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk == 0 {
            drive_without_capacity(0, disk, drive);
        }
    });
    let ctx = Ctx::background();

    let space = pools.get_server_pools_available_space(&ctx, WRITABLE_BUCKET, FIRST_NAME, SMALL_WRITE).await;
    assert_eq!(space.0[0].available, free_of_one_drive() * 3,
        "the drive that answers no capacity counts for nothing, the three that answer make the space of the pool");
    assert_eq!(pools.get_available_pool_idx(&ctx, WRITABLE_BUCKET, FIRST_NAME, SMALL_WRITE).await, 0,
        "the pool of the node is still chosen while three of its drives can hold the write");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_and_the_set_a_write_is_asked_about_must_both_be_ones_the_node_has() {
    let (pools, _drives) = writable_pools(2, 4);

    let disks = pools.get_disks(1, 0).expect("the second pool of the node and its only set are there");
    assert_eq!(disks.len(), 4, "the set of that pool holds the four drives of the node");

    let error = pools.get_disks(2, 0).err().expect("the node has no third pool");
    assert_eq!(error.to_string(), "Matching pool 3rd, set 1st not found", "a pool the node does not have is named by its place");
    let error = pools.get_disks(0, 1).err().expect("the pool of the node has no second set");
    assert_eq!(error.to_string(), "Matching pool 1st, set 2nd not found", "a set the pool does not have is named by its place");
}
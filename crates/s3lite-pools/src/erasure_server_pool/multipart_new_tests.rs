//! Where a new multipart upload is placed when a node has more than one pool, what a conditional upload checks before
//! it is placed, and what the listing of the open uploads of a bucket answers.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool_rebalance::{RebalanceInfo, REBAL_STARTED};
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::BucketNameInvalid;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const KEY: &str = "archive/big.bin";

/// The If-None-Match style condition of a client: it fails the request when `fails`, and counts how often it was asked.
fn condition(fails: bool, asked: Arc<AtomicUsize>) -> CheckPreconditionFn {
    Arc::new(move |_: ObjectInfo| -> BoxFuture<'static, bool> {
        asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { fails })
    })
}

fn conditional(fails: bool, asked: &Arc<AtomicUsize>) -> ObjectOptions {
    ObjectOptions { check_precond_fn: Some(condition(fails, asked.clone())), ..Default::default() }
}

async fn start(pools: &ErasureServerPools, options: ObjectOptions) -> Result<NewMultipartUploadResult> {
    pools.new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, options).await
}

/// The object the conditions of the tests below are judged against.
async fn write_current(pools: &ErasureServerPools) {
    let mut body = body_of(WRITABLE_BYTES);
    let api: &ErasureServerPools = pools;
    api.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, KEY), &mut body, Default::default()).await.unwrap();
}

/// How many open uploads of the key one pool holds.
async fn uploads_in(pools: &ErasureServerPools, pool: usize) -> usize {
    pools.server_pools[pool].list_multipart_uploads_exact(&Ctx::background(), WRITABLE_BUCKET, KEY).await.unwrap().uploads.len()
}

/// A pool that is being decommissioned takes no new upload.
pub(super) fn decommission(pools: &ErasureServerPools, pool: usize) {
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[pool].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;
}

/// A rebalance that is moving the data of `pool` away.
fn rebalance(pools: &ErasureServerPools, pool: usize) {
    let stats = |participating: bool| Some(RebalanceStats { participating, info: RebalanceInfo { status: REBAL_STARTED, ..Default::default() }, ..Default::default() });
    *pools.rebal_meta.write() = Some(RebalanceMeta { id: "rebalance-1".into(), pool_stats: (0..2).map(|index| stats(index == pool)).collect(), ..Default::default() });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_upload_of_two_pools_is_placed_once_the_condition_holds_and_the_condition_is_asked_once() {
    let (pools, _) = writable_pools(2, 4);
    write_current(&pools).await;
    let asked = Arc::new(AtomicUsize::new(0));

    let started = start(&pools, conditional(false, &asked)).await.expect("the condition holds for the object that is there");

    assert_eq!(asked.load(Ordering::SeqCst), 1, "the condition was judged once on the logical object, not again by the pool that got the upload");
    assert_eq!(uploads_in(&pools, 0).await + uploads_in(&pools, 1).await, 1, "the upload is in one pool");
    assert!(pools.mp_cache.contains_key(&started.upload_id), "the node remembers the upload it started");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_upload_that_the_caller_already_locked_is_placed_without_taking_the_lock_again() {
    let (pools, _) = writable_pools(2, 4);
    write_current(&pools).await;
    let asked = Arc::new(AtomicUsize::new(0));

    start(&pools, ObjectOptions { no_lock: true, ..conditional(false, &asked) }).await.expect("the lock of the caller covers the upload");

    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(uploads_in(&pools, 0).await + uploads_in(&pools, 1).await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_upload_of_a_key_nobody_wrote_is_placed_without_the_condition_being_asked() {
    let (pools, _) = writable_pools(2, 4);
    let asked = Arc::new(AtomicUsize::new(0));

    start(&pools, conditional(true, &asked)).await.expect("an absent key meets no condition that needs an object");

    assert_eq!(asked.load(Ordering::SeqCst), 0, "there was no object to judge");
    assert_eq!(uploads_in(&pools, 0).await + uploads_in(&pools, 1).await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_upload_whose_condition_fails_is_refused_and_leaves_no_upload() {
    let (pools, _) = writable_pools(2, 4);
    write_current(&pools).await;
    let asked = Arc::new(AtomicUsize::new(0));

    let error = start(&pools, conditional(true, &asked)).await.expect_err("the condition fails against the object that is there");

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&error).is_some(), "{error:#}");
    assert_eq!(uploads_in(&pools, 0).await + uploads_in(&pools, 1).await, 0, "a refused upload was not started");
    let lock_is_free = pools.new_ns_lock(WRITABLE_BUCKET, &[KEY]).get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.is_ok();
    assert!(lock_is_free, "the lock of the name was released");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_upload_of_a_replica_is_never_judged_by_the_condition_it_carries() {
    let (pools, _) = writable_pools(2, 4);
    let asked = Arc::new(AtomicUsize::new(0));

    start(&pools, ObjectOptions { replication_request: true, ..conditional(true, &asked) }).await.expect("a replica keeps the semantics of the set layer");

    assert_eq!(asked.load(Ordering::SeqCst), 0, "the pools did not judge the condition of a replica");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_upload_joins_the_pool_that_already_holds_an_upload_of_the_key() {
    let (pools, _) = writable_pools(2, 4);
    pools.server_pools[1].new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, Default::default()).await.unwrap();

    start(&pools, Default::default()).await.unwrap();

    assert_eq!(uploads_in(&pools, 1).await, 2, "both uploads of the key are in the pool that had the first one");
    assert_eq!(uploads_in(&pools, 0).await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_is_being_decommissioned_does_not_attract_the_new_upload_of_a_key_it_holds_an_upload_of() {
    let (pools, _) = writable_pools(2, 4);
    pools.server_pools[0].new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, Default::default()).await.unwrap();
    decommission(&pools, 0);

    start(&pools, Default::default()).await.unwrap();

    assert_eq!(uploads_in(&pools, 0).await, 1, "the pool that is leaving got no new upload");
    assert_eq!(uploads_in(&pools, 1).await, 1, "the new upload is in the pool that stays");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_is_giving_its_data_away_does_not_attract_the_new_upload_of_a_key_it_holds_an_upload_of() {
    let (pools, _) = writable_pools(2, 4);
    pools.server_pools[0].new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, Default::default()).await.unwrap();
    rebalance(&pools, 0);

    start(&pools, Default::default()).await.unwrap();

    assert_eq!(uploads_in(&pools, 0).await, 1, "the rebalancing pool got no new upload");
    assert_eq!(uploads_in(&pools, 1).await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_data_movement_never_starts_its_upload_in_the_pool_it_is_moving_away_from() {
    let (pools, _) = writable_pools(2, 4);
    decommission(&pools, 1);

    let error = start(&pools, ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() }).await.expect_err("the only pool that takes uploads is the source");

    assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&error).is_some(), "{error:#}");
    assert_eq!(uploads_in(&pools, 0).await + uploads_in(&pools, 1).await, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_open_uploads_of_a_bucket_nobody_made_are_refused_with_the_bucket() {
    let (pools, _) = writable_pools(2, 4);
    let args = ListUploadsArgs { bucket: "nobody-made-this", prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 };

    let error = pools.list_multipart_uploads(&Ctx::background(), args).await.expect_err("the bucket does not exist");

    assert!(is_err_bucket_not_found(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_of_the_uploads_that_names_a_key_answers_the_uploads_of_that_key_once() {
    let (pools, _) = writable_pools(2, 4);
    let first = start(&pools, Default::default()).await.unwrap();
    let other = pools.new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, "other/key.bin", Default::default()).await.unwrap();

    let listed = pools.list_multipart_uploads(&Ctx::background(), ListUploadsArgs { bucket: WRITABLE_BUCKET, prefix: KEY, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 }).await.unwrap();

    let ids: Vec<&str> = listed.uploads.iter().map(|upload| upload.upload_id.as_str()).collect();
    assert_eq!(ids, [first.upload_id.as_str()], "the upload of the prefix, once; the other key is not listed: {ids:?} {}", other.upload_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_upload_of_a_replica_that_reconciles_or_of_a_data_movement_is_judged_once_by_the_pool_that_stores_it() {
    let (pools, _) = writable_pools(2, 4);
    write_current(&pools).await;
    let asked = Arc::new(AtomicUsize::new(0));

    start(&pools, ObjectOptions { replica_lock_reconcile: true, ..conditional(false, &asked) }).await.expect("a reconciling write keeps the semantics of the set layer");
    assert_eq!(asked.load(Ordering::SeqCst), 1, "the pools judged nothing, the pool that stores the upload judged once");
    start(&pools, ObjectOptions { data_movement: true, src_pool_idx: 1, ..conditional(false, &asked) }).await.expect("a movement keeps the semantics of the set layer");
    assert_eq!(asked.load(Ordering::SeqCst), 2, "the same for a movement");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_into_a_bucket_name_no_bucket_has_is_refused_and_so_is_the_listing_of_its_uploads() {
    let (pools, _) = writable_pools(2, 4);
    let ctx = Ctx::background();

    let started = pools.new_multipart_upload(&ctx, "x", KEY, Default::default()).await.expect_err("a bucket name of one letter");
    let listed = pools.list_multipart_uploads(&ctx, ListUploadsArgs { bucket: "x", prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 }).await.expect_err("a bucket name of one letter");

    for refusal in [started, listed] {
        assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&refusal).is_some(), "{refusal:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_upload_whose_name_stays_locked_longer_than_it_waits_gives_up() {
    let (pools, _) = writable_pools(2, 4);
    pools.deps.operation_timeout.timeout.store(100_000_000, Ordering::SeqCst);
    let lock = pools.new_ns_lock(WRITABLE_BUCKET, &[&encode_dir_object(KEY)]);
    let held = lock.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("the lock is free");
    let asked = Arc::new(AtomicUsize::new(0));

    let refusal = start(&pools, conditional(false, &asked)).await.expect_err("the name is held");
    lock.unlock_exclusive(held);

    assert!(refusal.to_string().contains("timed out"), "{refusal:#}");
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_of_a_node_with_no_room_for_the_key_is_refused_as_a_full_node() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| {
        drive.total_space = 0;
        drive.free_space = 0;
    });

    let refusal = start(&pools, Default::default()).await.expect_err("no pool can take a new key");

    assert!(s3lite_errkit::find::<_, StorageFull>(&refusal).is_some(), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_uploads_of_a_bucket_whose_drives_cannot_list_their_directories_are_refused_with_what_they_answered() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| drive.failure = Some(StorageError::DiskFull));
    let ctx = Ctx::background();

    let started = start(&pools, Default::default()).await.expect_err("the uploads of the key cannot be listed");
    for prefix in ["", KEY] {
        let listed = pools.list_multipart_uploads(&ctx, ListUploadsArgs { bucket: WRITABLE_BUCKET, prefix, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 }).await;
        let refusal = listed.err().unwrap_or_else(|| panic!("prefix {prefix:?}: the drives could not list"));
        assert!(!is_err_bucket_not_found(&refusal), "prefix {prefix:?}: {refusal:#}");
    }
    assert!(!is_err_bucket_not_found(&started), "{started:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_uploads_of_a_key_whose_directory_the_drives_cannot_list_are_refused_with_what_they_answered_and_no_upload_is_started() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| drive.dir_listing_failure = Some(StorageError::DiskFull));
    let ctx = Ctx::background();

    let started = start(&pools, Default::default()).await.expect_err("the uploads of the key cannot be listed");
    let listed = pools.list_multipart_uploads(&ctx, ListUploadsArgs { bucket: WRITABLE_BUCKET, prefix: KEY, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 }).await;

    assert!(s3lite_errkit::find::<_, StorageFull>(&started).is_some(), "{started:#}");
    let refusal = listed.err().expect("the uploads of the key cannot be listed");
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&refusal).is_some(), "{refusal:#}");
}
